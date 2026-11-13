#include "iot_device.h"
#include "iot_frame.h"
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
typedef struct { const uint8_t *s; size_t n, i; } cursor;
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
            if (ch == 0) return false;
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
    char value[sizeof(frame->method)];
    bool found = false;
    if (!take(&p, '{')) return;
    for (;;) {
        char key[16];
        if (take(&p, '}')) break;
        if (!string(&p, key, sizeof(key)) || !take(&p, ':')) return;
        if (strcmp(key, "method") == 0) {
            if (found || !string(&p, value, sizeof(value))) return;
            found = true;
        } else if (!scan(&p, 1)) {
            return;
        }
        if (take(&p, '}')) break;
        if (!take(&p, ',')) return;
    }
    skip(&p);
    if (found && p.i == p.n) {
        memcpy(frame->method, value, strlen(value) + 1U);
        frame->has_method = true;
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
        "device.device.get_status", "device.device.home",
        "device.device.estop",
        "device.job.download_progress", "device.job.started",
        "device.job.progress", "device.job.paused", "device.job.resumed",
        "device.job.finished", "device.job.failed",
        "device.job.state", "device.jog.position",
        "device.device.machine_state", "device.device.temperature",
        "device.device.fan_status", "device.device.light_status",
        "device.device.network", "device.device.alarm",
        "device.camera.capture", "device.camera.cancel",
        "device.camera.get_status", "device.camera.state",
        "device.camera.captured"
    };
    size_t i;
    if (frame == NULL || !frame->has_method) return false;
    for (i = 0; i < sizeof(methods) / sizeof(methods[0]); i++)
        if (strcmp(frame->method, methods[i]) == 0) return true;
    return false;
}

static bool optional_direct_value(const uint8_t *json, size_t len,
                                  const char *key, const uint8_t **value,
                                  size_t *value_len, bool *out_found) {
    cursor p = {json, len, 0};
    bool found = false;
    if (!take(&p, '{')) return false;
    for (;;) {
        char candidate[64];
        cursor parsed;
        size_t start;
        if (take(&p, '}')) break;
        if (!string(&p, candidate, sizeof(candidate)) || !take(&p, ':'))
            return false;
        parsed = p;
        skip(&parsed);
        start = parsed.i;
        if (!scan(&parsed, 1)) return false;
        if (strcmp(candidate, key) == 0) {
            if (found) return false;
            *value = json + start;
            *value_len = parsed.i - start;
            found = true;
        }
        p = parsed;
        if (take(&p, '}')) break;
        if (!take(&p, ',')) return false;
    }
    skip(&p);
    if (p.i != p.n) return false;
    *out_found = found;
    return true;
}

static bool direct_value(const uint8_t *json, size_t len, const char *key,
                         const uint8_t **value, size_t *value_len) {
    bool found = false;
    return optional_direct_value(json, len, key, value, value_len, &found) &&
           found;
}

static bool value_string(const uint8_t *value, size_t len, char *out,
                         size_t capacity) {
    cursor p = {value, len, 0};
    return string(&p, out, capacity) && (skip(&p), p.i == p.n);
}

static bool value_number(const uint8_t *value, size_t len, double *out) {
    char buffer[96];
    char *end;
    cursor p = {value, len, 0};
    size_t start;
    size_t number_len;
    skip(&p);
    start = p.i;
    if (!number(&p)) return false;
    number_len = p.i - start;
    skip(&p);
    if (p.i != p.n || number_len == 0 || number_len >= sizeof(buffer))
        return false;
    memcpy(buffer, value + start, number_len);
    buffer[number_len] = '\0';
    *out = strtod(buffer, &end);
    return end == buffer + number_len;
}

bool iot_json_root_string(const uint8_t *json, size_t len, const char *key,
                          char *out, size_t capacity) {
    const uint8_t *value;
    size_t value_len;
    return json != NULL && key != NULL && out != NULL &&
           direct_value(json, len, key, &value, &value_len) &&
           value_string(value, value_len, out, capacity);
}

bool iot_json_root_number(const uint8_t *json, size_t len, const char *key,
                          double *out) {
    const uint8_t *value;
    size_t value_len;
    return json != NULL && key != NULL && out != NULL &&
           direct_value(json, len, key, &value, &value_len) &&
           value_number(value, value_len, out);
}

bool iot_json_nested_string(const uint8_t *json, size_t len,
                            const char *object_key, const char *key,
                            char *out, size_t capacity) {
    const uint8_t *object;
    const uint8_t *value;
    size_t object_len;
    size_t value_len;
    return json != NULL && object_key != NULL && key != NULL && out != NULL &&
           direct_value(json, len, object_key, &object, &object_len) &&
           direct_value(object, object_len, key, &value, &value_len) &&
           value_string(value, value_len, out, capacity);
}

bool iot_json_nested_optional_string(const uint8_t *json, size_t len,
                                     const char *object_key, const char *key,
                                     char *out, size_t capacity,
                                     bool *out_present) {
    const uint8_t *object;
    const uint8_t *value = NULL;
    size_t object_len;
    size_t value_len = 0;
    bool present = false;
    if (json == NULL || object_key == NULL || key == NULL || out == NULL ||
        out_present == NULL ||
        !direct_value(json, len, object_key, &object, &object_len) ||
        !optional_direct_value(object, object_len, key, &value, &value_len,
                               &present)) {
        return false;
    }
    if (!present) {
        out[0] = '\0';
        *out_present = false;
        return true;
    }
    if (!value_string(value, value_len, out, capacity)) return false;
    *out_present = true;
    return true;
}

bool iot_json_nested_empty_object(const uint8_t *json, size_t len,
                                  const char *object_key) {
    const uint8_t *object;
    size_t object_len;
    cursor p;
    if (json == NULL || object_key == NULL ||
        !direct_value(json, len, object_key, &object, &object_len)) {
        return false;
    }
    p.s = object;
    p.n = object_len;
    p.i = 0;
    if (!take(&p, '{') || !take(&p, '}')) return false;
    skip(&p);
    return p.i == p.n;
}

bool iot_json_nested_number(const uint8_t *json, size_t len,
                            const char *object_key, const char *key,
                            double *out) {
    const uint8_t *object;
    const uint8_t *value;
    size_t object_len;
    size_t value_len;
    return json != NULL && object_key != NULL && key != NULL && out != NULL &&
           direct_value(json, len, object_key, &object, &object_len) &&
           direct_value(object, object_len, key, &value, &value_len) &&
           value_number(value, value_len, out);
}

bool iot_json_path3_string(const uint8_t *json, size_t len,
                           const char *key1, const char *key2,
                           const char *key3, char *out, size_t capacity) {
    const uint8_t *level1;
    const uint8_t *level2;
    const uint8_t *value;
    size_t level1_len;
    size_t level2_len;
    size_t value_len;
    return json != NULL && key1 != NULL && key2 != NULL && key3 != NULL &&
           out != NULL &&
           direct_value(json, len, key1, &level1, &level1_len) &&
           direct_value(level1, level1_len, key2, &level2, &level2_len) &&
           direct_value(level2, level2_len, key3, &value, &value_len) &&
           value_string(value, value_len, out, capacity);
}

bool iot_json_path4_string(const uint8_t *json, size_t len,
                           const char *key1, const char *key2,
                           const char *key3, const char *key4,
                           char *out, size_t capacity) {
    const uint8_t *level1;
    const uint8_t *level2;
    const uint8_t *level3;
    const uint8_t *value;
    size_t level1_len;
    size_t level2_len;
    size_t level3_len;
    size_t value_len;
    return json != NULL && key1 != NULL && key2 != NULL && key3 != NULL &&
           key4 != NULL && out != NULL &&
           direct_value(json, len, key1, &level1, &level1_len) &&
           direct_value(level1, level1_len, key2, &level2, &level2_len) &&
           direct_value(level2, level2_len, key3, &level3, &level3_len) &&
           direct_value(level3, level3_len, key4, &value, &value_len) &&
           value_string(value, value_len, out, capacity);
}

bool iot_json_path3_value(const uint8_t *json, size_t len,
                          const char *key1, const char *key2,
                          const char *key3, char *out, size_t capacity) {
    const uint8_t *level1;
    const uint8_t *level2;
    const uint8_t *value;
    size_t level1_len;
    size_t level2_len;
    size_t value_len;
    if (json == NULL || key1 == NULL || key2 == NULL || key3 == NULL ||
        out == NULL ||
        !direct_value(json, len, key1, &level1, &level1_len) ||
        !direct_value(level1, level1_len, key2, &level2, &level2_len) ||
        !direct_value(level2, level2_len, key3, &value, &value_len) ||
        value_len + 1U > capacity) {
        return false;
    }
    memcpy(out, value, value_len);
    out[value_len] = '\0';
    return true;
}
