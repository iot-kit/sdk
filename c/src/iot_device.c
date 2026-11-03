#include "iot_device.h"
#include "iot_frame.h"
#include <stddef.h>
#include <stdint.h>
#include <string.h>
typedef struct { const uint8_t *s; size_t n, i; } cursor;
struct iot_device { size_t arena_used; };
static iot_device singleton;
static uint8_t singleton_arena[IOT_DEVICE_ARENA_BYTES];
static bool singleton_live;
static void skip(cursor *p) {
    while (p->i < p->n && (p->s[p->i] == ' ' || p->s[p->i] == '\n' ||
                           p->s[p->i] == '\r' || p->s[p->i] == '\t')) p->i++;
}
static bool take(cursor *p, uint8_t ch) {
    skip(p);
    if (p->i >= p->n || p->s[p->i] != ch) return false;
    p->i++; return true;
}
static bool digit(uint8_t ch) { return ch >= '0' && ch <= '9'; }
static int hex(uint8_t ch) {
    if (digit(ch)) return ch - '0';
    if (ch >= 'a' && ch <= 'f') return ch - 'a' + 10;
    return ch >= 'A' && ch <= 'F' ? ch - 'A' + 10 : -1;
}
static bool string(cursor *p, char *out, size_t cap) {
    size_t n = 0, k;
    int value;
    if (!take(p, '"')) return false;
    while (p->i < p->n) {
        uint8_t ch = p->s[p->i++];
        if (ch == '"') {
            if (out != NULL) out[n] = '\0';
            return true;
        }
        if (ch < 0x20) return false;
        if (ch == '\\') {
            if (p->i >= p->n) return false;
            ch = p->s[p->i++];
            if (ch == 'u') {
                value = 0;
                for (k = 0; k < 4; k++) {
                    int h;
                    if (p->i >= p->n || (h = hex(p->s[p->i++])) < 0)
                        return false;
                    value = value * 16 + h;
                }
                if (value > 0x7f) return false;
                ch = (uint8_t)value;
            } else {
                switch (ch) {
                case 'b': ch = '\b'; break;
                case 'f': ch = '\f'; break;
                case 'n': ch = '\n'; break;
                case 'r': ch = '\r'; break;
                case 't': ch = '\t'; break;
                case '"': case '\\': case '/': break;
                default: return false;
                }
            }
        }
        if (out != NULL) {
            if (n + 1 >= cap) return false;
            out[n++] = (char)ch;
        }
    }
    return false;
}
static bool number(cursor *p) {
    skip(p);
    if (p->i < p->n && p->s[p->i] == '-') p->i++;
    if (p->i >= p->n) return false;
    if (p->s[p->i] == '0') p->i++;
    else if (p->s[p->i] >= '1' && p->s[p->i] <= '9')
        do p->i++; while (p->i < p->n && digit(p->s[p->i]));
    else return false;
    if (p->i < p->n && p->s[p->i] == '.') {
        p->i++;
        if (p->i >= p->n || !digit(p->s[p->i])) return false;
        while (p->i < p->n && digit(p->s[p->i])) p->i++;
    }
    if (p->i < p->n && (p->s[p->i] == 'e' || p->s[p->i] == 'E')) {
        p->i++;
        if (p->i < p->n && (p->s[p->i] == '+' || p->s[p->i] == '-')) p->i++;
        if (p->i >= p->n || !digit(p->s[p->i])) return false;
        while (p->i < p->n && digit(p->s[p->i])) p->i++;
    }
    return true;
}
static bool literal(cursor *p, const char *text, size_t len) {
    skip(p);
    if (len > p->n - p->i || memcmp(p->s + p->i, text, len) != 0)
        return false;
    p->i += len;
    return true;
}
static bool scan(cursor *p, unsigned depth);
static bool container(cursor *p, uint8_t close, unsigned depth) {
    skip(p);
    if (p->i < p->n && p->s[p->i] == close) { p->i++; return true; }
    for (;;) {
        if (close == '}' && (!string(p, NULL, 0) || !take(p, ':')))
            return false;
        if (!scan(p, depth + 1)) return false;
        skip(p);
        if (p->i < p->n && p->s[p->i] == ',') { p->i++; continue; }
        return take(p, close);
    }
}
static bool scan(cursor *p, unsigned depth) {
    uint8_t ch;
    skip(p);
    if (depth > 64 || p->i >= p->n) return false;
    ch = p->s[p->i];
    if (ch == '"') return string(p, NULL, 0);
    if (ch == '{' || ch == '[') {
        p->i++;
        return container(p, ch == '{' ? '}' : ']', depth);
    }
    if (ch == 't') return literal(p, "true", 4);
    if (ch == 'f') return literal(p, "false", 5);
    if (ch == 'n') return literal(p, "null", 4);
    return number(p);
}

static bool u64(cursor *p, uint64_t *out) {
    uint64_t value = 0;
    skip(p);
    if (p->i >= p->n || !digit(p->s[p->i]) ||
        (p->s[p->i] == '0' && p->i + 1 < p->n &&
         digit(p->s[p->i + 1]))) return false;
    while (p->i < p->n && digit(p->s[p->i])) {
        uint8_t d = p->s[p->i++] - '0';
        if (value > (UINT64_MAX - d) / 10) return false;
        value = value * 10 + d;
    }
    *out = value;
    return true;
}

static bool addr(cursor *p, char *role, char *id) {
    bool role_seen = false, id_seen = false;
    if (!take(p, '{')) return false;
    for (;;) {
        char key[8];
        if (take(p, '}')) break;
        if (!string(p, key, sizeof(key)) || !take(p, ':')) return false;
        if (strcmp(key, "role") == 0) {
            if (role_seen || !string(p, role, 32)) return false;
            role_seen = true;
        } else if (strcmp(key, "id") == 0) {
            if (id_seen || !string(p, id, 129)) return false;
            id_seen = true;
        } else if (!scan(p, 1)) return false;
        if (take(p, '}')) break;
        if (!take(p, ',')) return false;
    }
    return role_seen && id_seen;
}
static void method(iot_frame *frame) {
    cursor p = {frame->payload, frame->payload_len, 0};
    if (!take(&p, '{')) return;
    for (;;) {
        char key[8];
        if (take(&p, '}')) return;
        if (!string(&p, key, sizeof(key)) || !take(&p, ':')) return;
        if (strcmp(key, "method") == 0) {
            frame->has_method =
                string(&p, frame->method, sizeof(frame->method));
            return;
        }
        if (!scan(&p, 1) || take(&p, '}') || !take(&p, ',')) return;
    }
}

iot_device_status iot_frame_decode(const uint8_t *json, size_t len,
                                   iot_frame *out) {
    unsigned seen = 0;
    cursor p = {json, len, 0};
    if (json == NULL || out == NULL || len == 0 ||
        len > IOT_FRAME_MAX_BYTES)
        return IOT_DEVICE_STATUS_INVALID_FRAME;
    memset(out, 0, sizeof(*out));
    if (!take(&p, '{')) return IOT_DEVICE_STATUS_INVALID_FRAME;
    for (;;) {
        char key[16];
        if (take(&p, '}')) break;
        if (!string(&p, key, sizeof(key)) || !take(&p, ':'))
            return IOT_DEVICE_STATUS_INVALID_FRAME;
        if (strcmp(key, "source") == 0) {
            if ((seen & 1) ||
                !addr(&p, out->source_role, out->source_id))
                return IOT_DEVICE_STATUS_INVALID_FRAME;
            seen |= 1;
        } else if (strcmp(key, "target") == 0) {
            if ((seen & 2) ||
                !addr(&p, out->target_role, out->target_id))
                return IOT_DEVICE_STATUS_INVALID_FRAME;
            seen |= 2;
        } else if (strcmp(key, "kind") == 0) {
            char value[8];
            if ((seen & 4) || !string(&p, value, sizeof(value)))
                return IOT_DEVICE_STATUS_INVALID_FRAME;
            if (strcmp(value, "req") == 0) out->kind = IOT_FRAME_REQ;
            else if (strcmp(value, "resp") == 0) out->kind = IOT_FRAME_RESP;
            else if (strcmp(value, "event") == 0) out->kind = IOT_FRAME_EVENT;
            else return IOT_DEVICE_STATUS_INVALID_FRAME;
            seen |= 4;
        } else if (strcmp(key, "request_id") == 0) {
            if (out->has_request_id || !u64(&p, &out->request_id))
                return IOT_DEVICE_STATUS_INVALID_FRAME;
            out->has_request_id = true;
        } else if (strcmp(key, "trace_id") == 0) {
            if (out->has_trace_id ||
                !string(&p, out->trace_id, sizeof(out->trace_id)))
                return IOT_DEVICE_STATUS_INVALID_FRAME;
            out->has_trace_id = true;
        } else if (strcmp(key, "payload") == 0) {
            if (seen & 8) return IOT_DEVICE_STATUS_INVALID_FRAME;
            skip(&p);
            out->payload = p.s + p.i;
            if (!scan(&p, 0)) return IOT_DEVICE_STATUS_INVALID_FRAME;
            out->payload_len = (size_t)(p.s + p.i - out->payload);
            seen |= 8;
        } else if (!scan(&p, 1)) {
            return IOT_DEVICE_STATUS_INVALID_FRAME;
        }
        if (take(&p, '}')) break;
        if (!take(&p, ',')) return IOT_DEVICE_STATUS_INVALID_FRAME;
    }
    skip(&p);
    if (p.i != p.n || seen != 15 ||
        (out->kind == IOT_FRAME_EVENT && out->has_request_id) ||
        (out->kind != IOT_FRAME_EVENT && !out->has_request_id))
        return IOT_DEVICE_STATUS_INVALID_FRAME;
    method(out);
    return IOT_DEVICE_STATUS_OK;
}

static bool put(uint8_t *out, size_t cap, size_t *used,
                const void *data, size_t len) {
    if (*used > cap || len > cap - *used || (len > 0 && data == NULL))
        return false;
    if (len > 0) memcpy(out + *used, data, len);
    *used += len;
    return true;
}
static bool put_string(uint8_t *out, size_t cap, size_t *used,
                       const char *text) {
    static const char digits[] = "0123456789abcdef";
    size_t i;
    if (!put(out, cap, used, "\"", 1)) return false;
    for (i = 0; text[i] != '\0'; i++) {
        uint8_t ch = (uint8_t)text[i];
        if (ch == '"' || ch == '\\') {
            char escaped[2] = {'\\', (char)ch};
            if (!put(out, cap, used, escaped, sizeof(escaped))) return false;
        } else if (ch < 0x20) {
            char escaped[6] = {'\\', 'u', '0', '0',
                               digits[ch >> 4], digits[ch & 15]};
            if (!put(out, cap, used, escaped, sizeof(escaped))) return false;
        } else if (!put(out, cap, used, &ch, 1)) return false;
    }
    return put(out, cap, used, "\"", 1);
}
static bool put_u64(uint8_t *out, size_t cap, size_t *used, uint64_t value) {
    char digits[20];
    size_t n = 0;
    do {
        digits[n++] = (char)('0' + value % 10);
        value /= 10;
    } while (value != 0);
    while (n > 0)
        if (!put(out, cap, used, &digits[--n], 1)) return false;
    return true;
}
size_t iot_frame_encode(const iot_frame *frame, uint8_t *out, size_t cap) {
    size_t used = 0;
    const char *kind;
#define ADD(text) put(out, cap, &used, (text), sizeof(text) - 1)
    if (frame == NULL || out == NULL) return 0;
    if (!ADD("{\"source\":{\"role\":") ||
        !put_string(out, cap, &used, frame->source_role) ||
        !ADD(",\"id\":") ||
        !put_string(out, cap, &used, frame->source_id) ||
        !ADD("},\"target\":{\"role\":") ||
        !put_string(out, cap, &used, frame->target_role) ||
        !ADD(",\"id\":") ||
        !put_string(out, cap, &used, frame->target_id) ||
        !ADD("},\"kind\":")) return 0;
    kind = frame->kind == IOT_FRAME_REQ ? "req" :
           frame->kind == IOT_FRAME_RESP ? "resp" : "event";
    if (!put_string(out, cap, &used, kind) ||
        (frame->has_request_id &&
         (!ADD(",\"request_id\":") ||
          !put_u64(out, cap, &used, frame->request_id))) ||
        (frame->has_trace_id &&
         (!ADD(",\"trace_id\":") ||
          !put_string(out, cap, &used, frame->trace_id))) ||
        !ADD(",\"payload\":") ||
        !put(out, cap, &used, frame->payload, frame->payload_len) ||
        !ADD("}")) return 0;
#undef ADD
    return used;
}

bool iot_frame_known_method(const iot_frame *frame) {
    static const char *methods[] = {
        "device.job.download", "device.job.load", "device.job.start",
        "device.job.pause", "device.job.resume", "device.job.cancel",
        "device.jog.start", "device.jog.stop", "device.device.set_light",
        "device.device.beep", "device.device.set_fan",
        "device.device.get_status", "device.device.estop",
        "device.job.download_progress", "device.job.started",
        "device.job.progress", "device.job.paused", "device.job.resumed",
        "device.job.finished", "device.job.failed",
        "device.device.machine_state", "device.device.temperature",
        "device.device.fan_status", "device.device.light_status",
        "device.device.network", "device.device.alarm"
    };
    size_t i;
    if (frame == NULL || !frame->has_method) return false;
    for (i = 0; i < sizeof(methods) / sizeof(methods[0]); i++)
        if (strcmp(frame->method, methods[i]) == 0) return true;
    return false;
}

static void set_error(iot_device_error *error, iot_device_status code,
                      const char *text) {
    if (error != NULL) {
        error->code = code;
        error->message.data = (uint8_t *)text;
        error->message.len = strlen(text);
    }
}
static bool live(const iot_device *device) {
    return device == &singleton && singleton_live;
}
iot_device *iot_device_new(const char *config_json, iot_device_error *error) {
    size_t len = 0;
    set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (config_json == NULL || config_json[0] == '\0') {
        set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "config_json must not be NULL or empty");
        return NULL;
    }
    if (singleton_live) {
        set_error(error, IOT_DEVICE_STATUS_SDK_ERROR,
                  "only one iot_device instance is supported");
        return NULL;
    }
    while (len < sizeof(singleton_arena) && config_json[len] != '\0') len++;
    if (len == sizeof(singleton_arena)) {
        set_error(error, IOT_DEVICE_STATUS_INVALID_CONFIG,
                  "config exceeds IOT_DEVICE_ARENA_BYTES");
        return NULL;
    }
    memcpy(singleton_arena, config_json, len + 1);
    memset(&singleton, 0, sizeof(singleton));
    singleton.arena_used = len + 1;
    singleton_live = true;
    return &singleton;
}
void iot_device_free(iot_device *device) {
    if (device == &singleton) {
        singleton_live = false;
        singleton.arena_used = 0;
    }
}
bool iot_device_feed_rx(iot_device *device, const uint8_t *frame_json,
                        size_t frame_len, iot_device_error *error) {
    iot_frame frame;
    set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || frame_json == NULL) {
        set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device and frame_json are required");
        return false;
    }
    if (iot_frame_decode(frame_json, frame_len, &frame) !=
        IOT_DEVICE_STATUS_OK) {
        set_error(error, IOT_DEVICE_STATUS_INVALID_FRAME,
                  "inbound frame is invalid");
        return false;
    }
    set_error(error, IOT_DEVICE_STATUS_SDK_ERROR,
              "session queue is deferred to the next C milestone");
    return false;
}
bool iot_device_poll_tx(iot_device *device, iot_device_bytes *out_frame,
                        iot_device_error *error) {
    set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (out_frame != NULL) { out_frame->data = NULL; out_frame->len = 0; }
    if (!live(device) || out_frame == NULL) {
        set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device and out_frame are required");
        return false;
    }
    return false;
}
bool iot_device_tick(iot_device *device, uint64_t now_ms,
                     iot_device_error *error) {
    (void)now_ms;
    set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device)) {
        set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device is required");
        return false;
    }
    set_error(error, IOT_DEVICE_STATUS_SDK_ERROR,
              "session processing is deferred to the next C milestone");
    return false;
}
void iot_device_free_string(iot_device_bytes value) {
    (void)value;
}
