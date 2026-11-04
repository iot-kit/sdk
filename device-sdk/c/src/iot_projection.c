#include "iot_runtime_internal.h"

#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#define STATE_JSON_CAPACITY 2048U

void iot_set_error(iot_device_error *error, iot_device_status code,
                   const char *message) {
    if (error != NULL) {
        error->code = code;
        error->message.data = (uint8_t *)message;
        error->message.len = strlen(message);
    }
}

static const char *phase_name(job_phase phase) {
    static const char *names[] = {
        "empty",      "downloading", "downloaded", "loading", "loaded",
        "running",    "finished",    "failed",     "cancelled"
    };
    return names[(size_t)phase];
}

bool iot_json_escape(const char *input, char *out, size_t capacity) {
    size_t used = 0;
    while (*input != '\0') {
        unsigned char ch = (unsigned char)*input++;
        const char *escape = NULL;
        if (ch == '"') escape = "\\\"";
        else if (ch == '\\') escape = "\\\\";
        else if (ch == '\n') escape = "\\n";
        else if (ch == '\r') escape = "\\r";
        else if (ch == '\t') escape = "\\t";
        if (escape != NULL) {
            size_t n = strlen(escape);
            if (n > capacity - used - 1U) return false;
            memcpy(out + used, escape, n);
            used += n;
        } else {
            if (ch < 0x20 || used + 1 >= capacity) return false;
            out[used++] = (char)ch;
        }
    }
    out[used] = '\0';
    return true;
}

static bool queue_frame(iot_device *device, const char *target_role,
                        const char *target_id, iot_frame_kind kind,
                        bool has_request_id, uint64_t request_id,
                        const char *payload) {
    size_t index;
    iot_frame frame;
    if (device->tx_count == IOT_TX_CAPACITY) return false;
    memset(&frame, 0, sizeof(frame));
    (void)snprintf(frame.source_role, sizeof(frame.source_role), "device");
    (void)snprintf(frame.source_id, sizeof(frame.source_id), "%s",
                   device->device_id);
    (void)snprintf(frame.target_role, sizeof(frame.target_role), "%s",
                   target_role);
    (void)snprintf(frame.target_id, sizeof(frame.target_id), "%s", target_id);
    frame.kind = kind;
    frame.has_request_id = has_request_id;
    frame.request_id = request_id;
    frame.payload = (const uint8_t *)payload;
    frame.payload_len = strlen(payload);
    index = (device->tx_head + device->tx_count) % IOT_TX_CAPACITY;
    device->tx[index].len = iot_frame_encode(
        &frame, device->tx[index].data, sizeof(device->tx[index].data));
    if (device->tx[index].len == 0) return false;
    device->tx_count++;
    return true;
}

bool iot_queue_response(iot_device *device, const iot_frame *request,
                        const char *result_json) {
    char payload[3072];
    int length = snprintf(payload, sizeof(payload),
                          "{\"request_id\":%" PRIu64 ",\"ok\":%s}",
                          request->request_id, result_json);
    return length > 0 && (size_t)length < sizeof(payload) &&
           queue_frame(device, request->source_role, request->source_id,
                       IOT_FRAME_RESP, true, request->request_id, payload);
}

bool iot_queue_error(iot_device *device, const iot_frame *request,
                     const char *message) {
    char escaped[512];
    char payload[768];
    int length;
    if (!iot_json_escape(message, escaped, sizeof(escaped))) return false;
    length = snprintf(payload, sizeof(payload),
                      "{\"request_id\":%" PRIu64
                      ",\"err\":{\"kind\":\"bad_params\","
                      "\"message\":\"%s\"}}",
                      request->request_id, escaped);
    return length > 0 && (size_t)length < sizeof(payload) &&
           queue_frame(device, request->source_role, request->source_id,
                       IOT_FRAME_RESP, true, request->request_id, payload);
}

static bool queue_event(iot_device *device, const observer *target,
                        const char *method, const char *params) {
    char payload[3072];
    int length = snprintf(payload, sizeof(payload),
                          "{\"method\":\"%s\",\"params\":%s}", method,
                          params);
    return length > 0 && (size_t)length < sizeof(payload) &&
           queue_frame(device, target->role, target->id, IOT_FRAME_EVENT,
                       false, 0, payload);
}

bool iot_add_observer(iot_device *device, const iot_frame *request) {
    size_t i;
    for (i = 0; i < device->observer_count; i++) {
        if (strcmp(device->observers[i].role, request->source_role) == 0 &&
            strcmp(device->observers[i].id, request->source_id) == 0) {
            return true;
        }
    }
    if (device->observer_count == IOT_OBSERVER_CAPACITY) return false;
    (void)snprintf(device->observers[device->observer_count].role,
                   sizeof(device->observers[0].role), "%s",
                   request->source_role);
    (void)snprintf(device->observers[device->observer_count].id,
                   sizeof(device->observers[0].id), "%s", request->source_id);
    device->observer_count++;
    return true;
}

static bool job_params(const iot_device *device, char *out, size_t capacity) {
    char reason[512];
    char job_id[96];
    char progress[512];
    int progress_len;
    int length;
    if (!iot_json_escape(device->failure_reason, reason, sizeof(reason)))
        return false;
    if (device->job_id[0] == '\0')
        (void)snprintf(job_id, sizeof(job_id), "null");
    else
        (void)snprintf(job_id, sizeof(job_id), "\"%s\"", device->job_id);
    if (device->phase == JOB_DOWNLOADING && !device->total_known) {
        progress_len = snprintf(progress, sizeof(progress),
                                "{\"mode\":\"indeterminate\","
                                "\"bytes_received\":%" PRIu64 "}",
                                device->bytes_received);
    } else if (device->phase == JOB_DOWNLOADING ||
               device->phase == JOB_DOWNLOADED) {
        progress_len = snprintf(
            progress, sizeof(progress),
            "{\"mode\":\"determinate\",\"percent\":%u,"
            "\"bytes_received\":%" PRIu64 ",\"bytes_total\":%" PRIu64
            "}",
            device->percent, device->bytes_received, device->bytes_total);
    } else if (device->phase == JOB_LOADING || device->phase == JOB_EMPTY) {
        progress_len = snprintf(progress, sizeof(progress),
                                "{\"mode\":\"indeterminate\"}");
    } else {
        uint64_t eta = 0;
        if (device->phase == JOB_RUNNING &&
            device->processed_ms < (double)device->plan.duration_ms) {
            eta = (uint64_t)(((double)device->plan.duration_ms -
                              device->processed_ms) /
                             (device->time_scale * 1000.0));
        }
        progress_len = snprintf(
            progress, sizeof(progress),
            "{\"mode\":\"determinate\",\"percent\":%u,"
            "\"segment\":%zu,\"eta_seconds\":%" PRIu64 "}",
            device->percent, device->segment_index, eta);
    }
    if (progress_len <= 0 || (size_t)progress_len >= sizeof(progress))
        return false;
    length = snprintf(
        out, capacity,
        "{\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
        ",\"job_id\":%s,\"phase\":\"%s\",\"progress\":%s,"
        "\"reason\":%s%s%s,\"simulated\":true,\"time_scale\":%.3f}",
        device->runtime_id, device->device_seq, job_id,
        phase_name(device->phase), progress,
        device->failure_reason[0] == '\0' ? "null" : "\"",
        device->failure_reason[0] == '\0' ? "" : reason,
        device->failure_reason[0] == '\0' ? "" : "\"",
        device->time_scale);
    return length > 0 && (size_t)length < capacity;
}

static bool position_params(const iot_device *device, char *out,
                            size_t capacity) {
    int length = snprintf(
        out, capacity,
        "{\"x\":%.6f,\"y\":%.6f,\"z\":%.6f,"
        "\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
        ",\"simulated\":true}",
        device->x, device->y, device->z, device->runtime_id,
        device->device_seq);
    return length > 0 && (size_t)length < capacity;
}

bool iot_emit_to(iot_device *device, const observer *target, bool job,
                 bool position) {
    char params[STATE_JSON_CAPACITY];
    if (job && (!job_params(device, params, sizeof(params)) ||
                !queue_event(device, target, "device.job.state", params)))
        return false;
    if (position && (!position_params(device, params, sizeof(params)) ||
                     !queue_event(device, target, "device.jog.position",
                                  params)))
        return false;
    return true;
}

static bool broadcast(iot_device *device, bool job, bool position) {
    size_t i;
    for (i = 0; i < device->observer_count; i++)
        if (!iot_emit_to(device, &device->observers[i], job, position))
            return false;
    return true;
}

bool iot_commit(iot_device *device, bool job, bool position) {
    device->device_seq++;
    return broadcast(device, job, position);
}

bool iot_emit_lifecycle(iot_device *device, const char *method,
                        const char *params) {
    size_t i;
    for (i = 0; i < device->observer_count; i++)
        if (!queue_event(device, &device->observers[i], method, params))
            return false;
    return true;
}

bool iot_device_poll_tx(iot_device *device, iot_device_bytes *out_frame,
                        iot_device_error *error) {
    tx_item *item;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (out_frame != NULL) {
        out_frame->data = NULL;
        out_frame->len = 0;
    }
    if (device == NULL || out_frame == NULL) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "device and out_frame are required");
        return false;
    }
    if (device->tx_count == 0) return false;
    item = &device->tx[device->tx_head];
    out_frame->data = item->data;
    out_frame->len = item->len;
    device->tx_head = (device->tx_head + 1U) % IOT_TX_CAPACITY;
    device->tx_count--;
    return true;
}

bool iot_device_snapshot_json(iot_device *device, uint8_t *out,
                              size_t capacity, size_t *out_len,
                              iot_device_error *error) {
    char job[STATE_JSON_CAPACITY];
    char position[512];
    int length;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (device == NULL || out == NULL || out_len == NULL ||
        !job_params(device, job, sizeof(job)) ||
        !position_params(device, position, sizeof(position))) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "snapshot output is invalid");
        return false;
    }
    length = snprintf((char *)out, capacity,
                      "{\"runtime_id\":\"%s\",\"seq\":%" PRIu64
                      ",\"state\":{\"job\":%s,\"position\":%s}}",
                      device->runtime_id, device->device_seq, job, position);
    if (length <= 0 || (size_t)length >= capacity) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "snapshot buffer is too small");
        return false;
    }
    *out_len = (size_t)length;
    return true;
}

void iot_device_free_string(iot_device_bytes value) {
    (void)value;
}
