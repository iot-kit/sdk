#include "iot_runtime_internal.h"

#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#define STATE_JSON_CAPACITY 4096U
#define CAMERA_FIXTURE_ID "bed-main-v1"
#define CAMERA_FIXTURE_SHA256 \
    "3cf756156ea37edf16f236a46fb4b8e8e18656e446ad543ceb466453a80afc31"
#define CAMERA_FIXTURE_BYTES 23404U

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

static const char *camera_phase_name(camera_phase phase) {
    static const char *names[] = {
        "idle", "capturing", "uploading", "ready", "failed", "cancelled"
    };
    return names[(size_t)phase];
}

static const char *homing_phase_name(homing_phase phase) {
    static const char *names[] = {"unknown", "homing", "homed", "failed"};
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

static bool queue_frame(iot_device *device, const char *source_id,
                        const char *target_role,
                        const char *target_id, iot_frame_kind kind,
                        bool has_request_id, uint64_t request_id,
                        const char *payload) {
    size_t index;
    iot_frame frame;
    if (device->tx_count == IOT_TX_CAPACITY) return false;
    memset(&frame, 0, sizeof(frame));
    (void)snprintf(frame.source_role, sizeof(frame.source_role), "device");
    (void)snprintf(frame.source_id, sizeof(frame.source_id), "%s",
                   source_id);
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
           queue_frame(device, device->device_id, request->source_role,
                       request->source_id,
                       IOT_FRAME_RESP, true, request->request_id, payload);
}

bool iot_queue_camera_response(iot_device *device, const iot_frame *request,
                               const char *result_json) {
    char payload[3072];
    int length = snprintf(payload, sizeof(payload),
                          "{\"request_id\":%" PRIu64 ",\"ok\":%s}",
                          request->request_id, result_json);
    return length > 0 && (size_t)length < sizeof(payload) &&
           queue_frame(device, device->camera_id, request->source_role,
                       request->source_id, IOT_FRAME_RESP, true,
                       request->request_id, payload);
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
           queue_frame(device, device->device_id, request->source_role,
                       request->source_id,
                       IOT_FRAME_RESP, true, request->request_id, payload);
}

bool iot_queue_camera_error(iot_device *device, const iot_frame *request,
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
           queue_frame(device, device->camera_id, request->source_role,
                       request->source_id, IOT_FRAME_RESP, true,
                       request->request_id, payload);
}

static bool queue_event(iot_device *device, const char *source_id,
                        const observer *target,
                        const char *method, const char *params) {
    char payload[3072];
    int length = snprintf(payload, sizeof(payload),
                          "{\"method\":\"%s\",\"params\":%s}", method,
                          params);
    return length > 0 && (size_t)length < sizeof(payload) &&
           queue_frame(device, source_id, target->role, target->id,
                       IOT_FRAME_EVENT,
                       false, 0, payload);
}

static bool add_observer(observer *observers, size_t *count,
                         const iot_frame *request, uint64_t idle_ms) {
    size_t i;
    for (i = 0; i < *count; i++) {
        if (strcmp(observers[i].role, request->source_role) == 0 &&
            strcmp(observers[i].id, request->source_id) == 0) {
            observers[i].renewed_at_ms = idle_ms;
            return true;
        }
    }
    if (*count == IOT_OBSERVER_CAPACITY) return false;
    (void)snprintf(observers[*count].role, sizeof(observers[0].role), "%s",
                   request->source_role);
    (void)snprintf(observers[*count].id, sizeof(observers[0].id), "%s",
                   request->source_id);
    observers[*count].renewed_at_ms = idle_ms;
    (*count)++;
    return true;
}

static void expire_observers(observer *observers, size_t *count,
                             uint64_t idle_ms) {
    size_t read;
    size_t keep = 0;
    for (read = 0; read < *count; read++) {
        if (idle_ms - observers[read].renewed_at_ms < IOT_OBSERVER_IDLE_LEASE_MS) {
            observers[keep++] = observers[read];
        }
    }
    *count = keep;
}

void iot_expire_observers(iot_device *device, uint64_t elapsed_ms) {
    /* Keep observers through the terminal event of an in-flight operation. */
    if (device->phase != JOB_DOWNLOADING && device->phase != JOB_LOADING &&
        device->phase != JOB_RUNNING && device->homing_phase != HOMING_ACTIVE &&
        !device->jog_active) {
        device->observer_idle_ms += elapsed_ms;
        expire_observers(device->observers, &device->observer_count,
                         device->observer_idle_ms);
    }
    if (device->camera_phase != CAMERA_CAPTURING &&
        device->camera_phase != CAMERA_UPLOADING) {
        device->camera_observer_idle_ms += elapsed_ms;
        expire_observers(device->camera_observers, &device->camera_observer_count,
                         device->camera_observer_idle_ms);
    }
}

bool iot_add_observer(iot_device *device, const iot_frame *request) {
    return add_observer(device->observers, &device->observer_count, request,
                        device->observer_idle_ms);
}

bool iot_add_camera_observer(iot_device *device,
                             const iot_frame *request) {
    return add_observer(device->camera_observers,
                        &device->camera_observer_count, request,
                        device->camera_observer_idle_ms);
}

static bool job_params(const iot_device *device, char *out, size_t capacity) {
    char reason[512];
    char job_id[96];
    char progress[512];
    char readiness[96];
    const char *block = iot_job_start_block(device);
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
    if (block == NULL)
        (void)snprintf(readiness, sizeof(readiness),
                       "{\"ready_seq\":\"%" PRIu64 "\",\"reason\":null}",
                       device->ready_seq);
    else
        (void)snprintf(readiness, sizeof(readiness),
                       "{\"ready_seq\":null,\"reason\":\"%s\"}", block);
    length = snprintf(
        out, capacity,
        "{\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
        ",\"job_id\":%s,\"phase\":\"%s\",\"progress\":%s,"
        "\"reason\":%s%s%s,\"simulated\":true,\"time_scale\":%.3f,"
        "\"readiness\":%s}",
        device->runtime_id, device->device_seq, job_id,
        phase_name(device->phase), progress,
        device->failure_reason[0] == '\0' ? "null" : "\"",
        device->failure_reason[0] == '\0' ? "" : reason,
        device->failure_reason[0] == '\0' ? "" : "\"",
        device->time_scale, readiness);
    return length > 0 && (size_t)length < capacity;
}

static bool position_params(const iot_device *device, char *out,
                            size_t capacity) {
    char escaped_reason[512];
    char reason[544];
    int length;
    if (device->homing_phase == HOMING_FAILED) {
        if (!iot_json_escape(device->homing_reason, escaped_reason,
                             sizeof(escaped_reason))) return false;
        length = snprintf(reason, sizeof(reason), ",\"reason\":\"%s\"",
                          escaped_reason);
        if (length <= 0 || (size_t)length >= sizeof(reason)) return false;
    } else {
        reason[0] = '\0';
    }
    length = snprintf(out, capacity,
                      "{\"x\":%.6f,\"y\":%.6f,\"z\":%.6f,"
                      "\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
                      ",\"homing\":\"%s\"%s,\"simulated\":true}",
                      device->x, device->y, device->z, device->runtime_id,
                      device->device_seq,
                      homing_phase_name(device->homing_phase), reason);
    return length > 0 && (size_t)length < capacity;
}

bool iot_emit_to(iot_device *device, const observer *target, bool job,
                 bool position) {
    char params[STATE_JSON_CAPACITY];
    if (job && (!job_params(device, params, sizeof(params)) ||
                !queue_event(device, device->device_id, target,
                             "device.job.state", params)))
        return false;
    if (position && (!position_params(device, params, sizeof(params)) ||
                     !queue_event(device, device->device_id, target,
                                  "device.jog.position", params)))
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
        if (!queue_event(device, device->device_id, &device->observers[i],
                         method, params))
            return false;
    return true;
}

static bool camera_params(const iot_device *device, bool captured,
                          char *out, size_t capacity) {
    char capture_id[96];
    char image[1024];
    char calibration[1024];
    char reason[768];
    char request_id[32];
    char escaped_capture_id[128];
    char escaped_image_id[512];
    char escaped_workspace_id[128];
    char escaped_device_id[256];
    char escaped_camera_id[256];
    char escaped_runtime_id[128];
    char escaped_placement[128];
    char escaped_captured_at[128];
    char escaped_reason_code[128];
    char escaped_reason[512];
    int length;
    if (!iot_json_escape(device->device_id, escaped_device_id,
                         sizeof(escaped_device_id)) ||
        !iot_json_escape(device->camera_id, escaped_camera_id,
                         sizeof(escaped_camera_id)) ||
        !iot_json_escape(device->camera_runtime_id, escaped_runtime_id,
                         sizeof(escaped_runtime_id)) ||
        !iot_json_escape(device->placement_revision, escaped_placement,
                         sizeof(escaped_placement))) return false;
    if (device->capture_id[0] == '\0') {
        (void)snprintf(capture_id, sizeof(capture_id), "null");
        (void)snprintf(image, sizeof(image), "null");
        (void)snprintf(calibration, sizeof(calibration), "null");
    } else {
        if (!iot_json_escape(device->capture_id, escaped_capture_id,
                             sizeof(escaped_capture_id)) ||
            !iot_json_escape(device->image_id, escaped_image_id,
                             sizeof(escaped_image_id)) ||
            !iot_json_escape(device->workspace_id, escaped_workspace_id,
                             sizeof(escaped_workspace_id)) ||
            !iot_json_escape(device->captured_at, escaped_captured_at,
                             sizeof(escaped_captured_at))) return false;
        (void)snprintf(capture_id, sizeof(capture_id), "\"%s\"",
                       escaped_capture_id);
        if (device->camera_phase == CAMERA_READY) {
            length = snprintf(
                image, sizeof(image),
                "{\"image_id\":\"%s\",\"image_url\":null,"
                "\"content_type\":\"image/jpeg\",\"width_px\":500,"
                "\"height_px\":300,\"size_bytes\":%u,"
                "\"sha256\":\"%s\",\"captured_at\":\"%s\","
                "\"clock_quality\":\"unsynchronized\","
                "\"fixture_id\":\"%s\"}",
                escaped_image_id, CAMERA_FIXTURE_BYTES,
                CAMERA_FIXTURE_SHA256, escaped_captured_at,
                CAMERA_FIXTURE_ID);
        } else {
            length = snprintf(image, sizeof(image),
                              "{\"image_id\":\"%s\","
                              "\"image_url\":null,"
                              "\"content_type\":\"image/jpeg\"}",
                              escaped_image_id);
        }
        if (length <= 0 || (size_t)length >= sizeof(image)) return false;
        length = snprintf(
            calibration, sizeof(calibration),
            "{\"calibration_id\":\"bed-main-v1-cal\","
            "\"mode\":\"device_rectified\",\"status\":\"valid\","
            "\"workspace_id\":\"%s\",\"workspace\":{"
            "\"width_mm\":500.0,\"height_mm\":300.0,"
            "\"origin\":\"device_profile\","
            "\"axes\":\"device_profile\"},"
            "\"pixel_to_workspace_mm\":[1,0,0,0,1,0,0,0,1],"
            "\"calibration_asset_id\":null,\"valid_for\":{"
            "\"device_id\":\"%s\",\"camera_id\":\"%s\","
            "\"device_config_revision\":\"sim-config-v1\"},"
            "\"measured_error_mm\":0.0}",
            escaped_workspace_id, escaped_device_id, escaped_camera_id);
        if (length <= 0 || (size_t)length >= sizeof(calibration)) return false;
    }
    if (device->camera_phase == CAMERA_FAILED) {
        if (!iot_json_escape(device->camera_reason_code, escaped_reason_code,
                             sizeof(escaped_reason_code)) ||
            !iot_json_escape(device->camera_reason_message, escaped_reason,
                             sizeof(escaped_reason))) return false;
        length = snprintf(reason, sizeof(reason),
                          "{\"code\":\"%s\",\"message\":\"%s\","
                          "\"retryable\":%s}",
                          escaped_reason_code, escaped_reason,
                          device->camera_reason_retryable ? "true" : "false");
        if (length <= 0 || (size_t)length >= sizeof(reason)) return false;
    } else {
        (void)snprintf(reason, sizeof(reason), "null");
    }
    if (device->camera_has_request) {
        (void)snprintf(request_id, sizeof(request_id), "%" PRIu64,
                       device->camera_request_id);
    } else {
        (void)snprintf(request_id, sizeof(request_id), "null");
    }
    if (captured) {
        length = snprintf(
            out, capacity,
            "{\"device_id\":\"%s\",\"camera_id\":\"%s\","
            "\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
            ",\"request_id\":%s,\"capture_id\":%s,\"image\":%s,"
            "\"calibration\":%s,\"placement_revision\":\"%s\","
            "\"simulated\":true}",
            escaped_device_id, escaped_camera_id, escaped_runtime_id,
            device->camera_seq, request_id, capture_id, image, calibration,
            escaped_placement);
    } else {
        length = snprintf(
            out, capacity,
            "{\"device_id\":\"%s\",\"camera_id\":\"%s\","
            "\"runtime_id\":\"%s\",\"device_seq\":%" PRIu64
            ",\"request_id\":%s,\"capture_id\":%s,\"phase\":\"%s\","
            "\"image\":%s,\"calibration\":%s,"
            "\"placement_revision\":\"%s\",\"reason\":%s,"
            "\"simulated\":true}",
            escaped_device_id, escaped_camera_id, escaped_runtime_id,
            device->camera_seq, request_id, capture_id,
            camera_phase_name(device->camera_phase), image, calibration,
            escaped_placement, reason);
    }
    return length > 0 && (size_t)length < capacity;
}

bool iot_emit_camera_to(iot_device *device, const observer *target) {
    char params[STATE_JSON_CAPACITY];
    return camera_params(device, false, params, sizeof(params)) &&
           queue_event(device, device->camera_id, target,
                       "device.camera.state", params);
}

bool iot_camera_commit(iot_device *device) {
    size_t i;
    device->camera_seq++;
    for (i = 0; i < device->camera_observer_count; i++)
        if (!iot_emit_camera_to(device, &device->camera_observers[i]))
            return false;
    return true;
}

bool iot_emit_camera_captured(iot_device *device) {
    char params[STATE_JSON_CAPACITY];
    size_t i;
    if (!camera_params(device, true, params, sizeof(params))) return false;
    for (i = 0; i < device->camera_observer_count; i++)
        if (!queue_event(device, device->camera_id,
                         &device->camera_observers[i],
                         "device.camera.captured", params))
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
    char camera[STATE_JSON_CAPACITY];
    int length;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (device == NULL || out == NULL || out_len == NULL ||
        !job_params(device, job, sizeof(job)) ||
        !position_params(device, position, sizeof(position)) ||
        !camera_params(device, false, camera, sizeof(camera))) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "snapshot output is invalid");
        return false;
    }
    length = snprintf((char *)out, capacity,
                      "{\"runtime_id\":\"%s\",\"seq\":%" PRIu64
                      ",\"camera_seq\":%" PRIu64
                      ",\"state\":{\"job\":%s,\"position\":%s,"
                      "\"camera\":%s}}",
                      device->runtime_id, device->device_seq,
                      device->camera_seq, job, position, camera);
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
