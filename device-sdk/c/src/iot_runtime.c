#include "iot_runtime_internal.h"

#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

#define JOG_EMIT_INTERVAL_MS 100U
#define HOME_DURATION_MS 500U
#define CAMERA_FIXTURE_ID "bed-main-v1"

static iot_device singleton;
static bool singleton_live;

static bool live(const iot_device *device) {
    return device == &singleton && singleton_live;
}

static bool queue_host_action(iot_device *device,
                              iot_device_host_action_kind kind,
                              const char *value) {
    size_t index;
    iot_device_host_action *action;
    if (device->action_count == IOT_HOST_ACTION_CAPACITY) {
        return false;
    }
    index = (device->action_head + device->action_count) %
            IOT_HOST_ACTION_CAPACITY;
    action = &device->actions[index];
    memset(action, 0, sizeof(*action));
    action->kind = kind;
    (void)snprintf(action->job_id, sizeof(action->job_id), "%s",
                   device->job_id);
    (void)snprintf(action->value, sizeof(action->value), "%s", value);
    device->action_count++;
    return true;
}

static bool queue_camera_upload(iot_device *device, const char *url,
                                const char *headers_json) {
    size_t index;
    iot_device_host_action *action;
    if (device->action_count == IOT_HOST_ACTION_CAPACITY) return false;
    index = (device->action_head + device->action_count) %
            IOT_HOST_ACTION_CAPACITY;
    action = &device->actions[index];
    memset(action, 0, sizeof(*action));
    action->kind = IOT_DEVICE_HOST_ACTION_UPLOAD_CAMERA;
    (void)snprintf(action->capture_id, sizeof(action->capture_id), "%s",
                   device->capture_id);
    (void)snprintf(action->image_id, sizeof(action->image_id), "%s",
                   device->image_id);
    (void)snprintf(action->value, sizeof(action->value), "%s", url);
    (void)snprintf(action->headers_json, sizeof(action->headers_json), "%s",
                   headers_json);
    (void)snprintf(action->fixture_id, sizeof(action->fixture_id), "%s",
                   CAMERA_FIXTURE_ID);
    device->action_count++;
    return true;
}

static bool same_job(iot_device *device, const char *job_id,
                     iot_device_error *error) {
    if (!live(device) || job_id == NULL || strcmp(job_id, device->job_id) != 0) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "callback job_id is not active");
        return false;
    }
    return true;
}
static bool handle_download(iot_device *device, const iot_frame *request,
                            iot_device_error *error) {
    char url[2048];
    char escaped_url[3072];
    char result[3584];
    observer target;
    if (device->phase == JOB_DOWNLOADING || device->phase == JOB_RUNNING ||
        device->phase == JOB_LOADING) {
        return iot_queue_error(device, request, "cannot download while job is active");
    }
    if (!iot_json_nested_string(request->payload, request->payload_len,
                                "params", "file_url", url, sizeof(url)) ||
        !iot_json_escape(url, escaped_url, sizeof(escaped_url))) {
        return iot_queue_error(device, request, "file_url is required");
    }
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    (void)snprintf(target.role, sizeof(target.role), "%s", request->source_role);
    (void)snprintf(target.id, sizeof(target.id), "%s", request->source_id);
    device->job_counter++;
    (void)snprintf(device->job_id, sizeof(device->job_id), "%s-job-%" PRIu64,
                   device->runtime_id, device->job_counter);
    device->phase = JOB_DOWNLOADING;
    device->ready_seq = 0;
    device->homing_loaded_job = false;
    device->bytes_received = 0;
    device->bytes_total = 0;
    device->total_known = false;
    device->percent = 0;
    device->failure_reason[0] = '\0';
    memset(&device->plan, 0, sizeof(device->plan));
    (void)snprintf(result, sizeof(result),
                   "{\"accepted\":\"download\",\"file_url\":\"%s\","
                   "\"job_id\":\"%s\"}",
                   escaped_url, device->job_id);
    if (!iot_queue_response(device, request, result) ||
        !iot_commit(device, true, false) ||
        !iot_emit_to(device, &target, false, true) ||
        !queue_host_action(device, IOT_DEVICE_HOST_ACTION_DOWNLOAD, url)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "download output queue is full");
        return false;
    }
    return true;
}
static bool handle_load(iot_device *device, const iot_frame *request,
                        iot_device_error *error) {
    char requested_job_id[64];
    char escaped_job_id[128];
    char result[192];
    const char *response = "{\"accepted\":\"load\"}";
    bool has_job_id;
    if (!iot_json_nested_optional_string(
            request->payload, request->payload_len, "params", "job_id",
            requested_job_id, sizeof(requested_job_id), &has_job_id)) {
        return iot_queue_error(device, request, "job_id must be a string");
    }
    if (has_job_id && (requested_job_id[0] == '\0' ||
                       strcmp(requested_job_id, device->job_id) != 0)) {
        return iot_queue_error(device, request,
                               "job_id does not match active job");
    }
    if (has_job_id) {
        if (!iot_json_escape(requested_job_id, escaped_job_id,
                             sizeof(escaped_job_id))) {
            return iot_queue_error(device, request, "job_id is invalid");
        }
        (void)snprintf(result, sizeof(result),
                       "{\"accepted\":\"load\",\"job_id\":\"%s\"}",
                       escaped_job_id);
        response = result;
    }
    if (device->phase != JOB_DOWNLOADED) {
        return iot_queue_error(device, request, "load requires downloaded job");
    }
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    device->phase = JOB_LOADING;
    if (!iot_queue_response(device, request, response) ||
        !iot_commit(device, true, false) ||
        !queue_host_action(device, IOT_DEVICE_HOST_ACTION_LOAD_GCODE, "")) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "load output queue is full");
        return false;
    }
    return true;
}

const char *iot_job_start_block(const iot_device *device) {
    if (device->phase != JOB_LOADED) return "job_not_loaded";
    if (device->jog_active) return "jog_active";
    if (device->homing_phase == HOMING_ACTIVE) return "homing";
    if (device->homing_phase == HOMING_FAILED) return "homing_failed";
    if (device->homing_phase != HOMING_HOMED || device->ready_seq == 0)
        return "home_required";
    return NULL;
}

static bool handle_start(iot_device *device, const iot_frame *request) {
    char runtime_id[sizeof(device->runtime_id)];
    char job_id[sizeof(device->job_id)];
    char ready_seq[21];
    char current_seq[sizeof(ready_seq)];
    char result[128];
    const char *block;
    if (!iot_json_nested_string(request->payload, request->payload_len,
                                "params", "runtime_id", runtime_id,
                                sizeof(runtime_id)) ||
        !iot_json_nested_string(request->payload, request->payload_len,
                                "params", "job_id", job_id, sizeof(job_id)) ||
        !iot_json_nested_string(request->payload, request->payload_len,
                                "params", "ready_seq", ready_seq,
                                sizeof(ready_seq)) ||
        runtime_id[0] == '\0' || job_id[0] == '\0' || ready_seq[0] == '\0') {
        return iot_queue_error(device, request, "start_guard_required");
    }
    if (strcmp(runtime_id, device->runtime_id) != 0 ||
        strcmp(job_id, device->job_id) != 0) {
        return iot_queue_error(device, request, "start_target_mismatch");
    }
    block = iot_job_start_block(device);
    if (block != NULL) return iot_queue_error(device, request, block);
    (void)snprintf(current_seq, sizeof(current_seq), "%" PRIu64,
                   device->ready_seq);
    if (strcmp(ready_seq, current_seq) != 0)
        return iot_queue_error(device, request, "start_readiness_stale");
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    /* Reserve the ACK and all start projections before committing motion. */
    if (IOT_TX_CAPACITY - device->tx_count < 1 + 3 * device->observer_count)
        return iot_queue_error(device, request, "start_output_busy");
    (void)snprintf(result, sizeof(result),
                   "{\"accepted\":\"start\",\"job_id\":\"%s\"}", job_id);
    if (!iot_queue_response(device, request, result)) return false;
    device->phase = JOB_RUNNING;
    device->ready_seq = 0;
    device->segment_index = 0;
    device->segment_elapsed_ms = 0.0;
    device->processed_ms = 0.0;
    device->percent = 0;
    return iot_commit(device, true, true) &&
           iot_emit_lifecycle(device, "device.job.started", "{}");
}

static bool handle_cancel(iot_device *device, const iot_frame *request,
                          iot_device_error *error) {
    char requested_job_id[64];
    char escaped_job_id[128];
    char result[192];
    const char *response = "{\"accepted\":\"cancel\"}";
    bool has_job_id;
    if (!iot_json_nested_optional_string(
            request->payload, request->payload_len, "params", "job_id",
            requested_job_id, sizeof(requested_job_id), &has_job_id)) {
        return iot_queue_error(device, request, "job_id must be a string");
    }
    if (has_job_id && (requested_job_id[0] == '\0' ||
                       strcmp(requested_job_id, device->job_id) != 0)) {
        return iot_queue_error(device, request,
                               "job_id does not match active job");
    }
    if (has_job_id) {
        if (!iot_json_escape(requested_job_id, escaped_job_id,
                             sizeof(escaped_job_id))) {
            return iot_queue_error(device, request, "job_id is invalid");
        }
        (void)snprintf(result, sizeof(result),
                       "{\"accepted\":\"cancel\",\"job_id\":\"%s\"}",
                       escaped_job_id);
        response = result;
    }
    if (device->phase != JOB_RUNNING) {
        return iot_queue_error(device, request, "cancel requires running job");
    }
    device->phase = JOB_CANCELLED;
    if (!iot_queue_response(device, request, response) ||
        !iot_commit(device, true, true)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "cancel output queue is full");
        return false;
    }
    return true;
}

static bool handle_jog_start(iot_device *device, const iot_frame *request,
                             const uint8_t *payload, size_t payload_len) {
    char axis[8];
    char direction[8];
    double feedrate;
    double jog_direction;
    if (device->phase == JOB_RUNNING || device->phase == JOB_LOADING ||
        device->homing_phase == HOMING_ACTIVE) {
        return iot_queue_error(device, request, "jog unavailable while job is active");
    }
    if (!iot_json_nested_string(payload, payload_len, "params", "axis", axis,
                                sizeof(axis)) ||
        strlen(axis) != 1 || strchr("xyz", axis[0]) == NULL ||
        !iot_json_nested_string(payload, payload_len, "params", "direction",
                                direction, sizeof(direction)) ||
        !iot_json_nested_number(payload, payload_len, "params", "feedrate",
                                &feedrate) || feedrate <= 0.0) {
        return iot_queue_error(device, request, "invalid jog params");
    }
    if (strcmp(direction, "+") == 0 || strcmp(direction, "pos") == 0) {
        jog_direction = 1.0;
    } else if (strcmp(direction, "-") == 0 ||
               strcmp(direction, "neg") == 0) {
        jog_direction = -1.0;
    } else {
        return iot_queue_error(device, request, "invalid jog direction");
    }
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    device->jog_direction = jog_direction;
    device->jog_axis = axis[0];
    device->jog_feedrate = feedrate;
    device->jog_active = true;
    device->ready_seq = 0;
    return iot_queue_response(device, request,
                          "{\"accepted\":\"start\"}") &&
           iot_commit(device, device->phase == JOB_LOADED, true);
}

static bool handle_jog_stop(iot_device *device, const iot_frame *request,
                            const uint8_t *payload, size_t payload_len) {
    char axis[8];
    if (!iot_json_nested_string(payload, payload_len, "params", "axis", axis,
                                sizeof(axis)) ||
        strlen(axis) != 1 || strchr("xyz", axis[0]) == NULL) {
        return iot_queue_error(device, request, "invalid jog axis");
    }
    if (device->jog_active && device->jog_axis == axis[0]) {
        device->jog_active = false;
    }
    return iot_queue_response(device, request,
                          "{\"accepted\":\"stop\"}") &&
           iot_commit(device, device->phase == JOB_LOADED, true);
}

static bool handle_status(iot_device *device, const iot_frame *request,
                          iot_device_error *error) {
    observer target;
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    (void)snprintf(target.role, sizeof(target.role), "%s", request->source_role);
    (void)snprintf(target.id, sizeof(target.id), "%s", request->source_id);
    if (!iot_queue_response(device, request,
                        "{\"accepted\":\"get_status\"}") ||
        !iot_emit_to(device, &target, true, true)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "status output queue is full");
        return false;
    }
    return true;
}

static bool handle_home(iot_device *device, const iot_frame *request,
                        iot_device_error *error) {
    if (!iot_json_nested_empty_object(request->payload, request->payload_len,
                                      "params")) {
        return iot_queue_error(device, request, "home params must be empty");
    }
    if (device->phase == JOB_RUNNING || device->jog_active ||
        device->homing_phase == HOMING_ACTIVE) {
        return iot_queue_error(device, request,
                               "home unavailable while motion is active");
    }
    if (!iot_add_observer(device, request)) {
        return iot_queue_error(device, request, "observer capacity reached");
    }
    device->homing_phase = HOMING_ACTIVE;
    device->ready_seq = 0;
    device->homing_loaded_job = device->phase == JOB_LOADED;
    device->homing_elapsed_ms = 0;
    device->homing_reason[0] = '\0';
    if (!iot_queue_response(device, request, "{\"accepted\":\"home\"}") ||
        !iot_commit(device, device->phase == JOB_LOADED, true)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "home output queue is full");
        return false;
    }
    return true;
}

static bool camera_active(camera_phase phase) {
    return phase == CAMERA_CAPTURING || phase == CAMERA_UPLOADING;
}

static bool handle_camera_capture(iot_device *device,
                                  const iot_frame *request,
                                  iot_device_error *error) {
    char capture_id[64];
    char device_id[129];
    char workspace_id[64];
    char image_id[256];
    char url[2048];
    char method[16];
    char expires_at[64];
    char content_type[64];
    char headers_json[1024];
    char escaped_capture_id[128];
    char escaped_runtime_id[128];
    char result[512];
    bool content_type_ok;
    if (!iot_json_nested_string(request->payload, request->payload_len,
                                "params", "capture_id", capture_id,
                                sizeof(capture_id)) ||
        !iot_json_nested_string(request->payload, request->payload_len,
                                "params", "device_id", device_id,
                                sizeof(device_id)) ||
        !iot_json_nested_string(request->payload, request->payload_len,
                                "params", "workspace_id", workspace_id,
                                sizeof(workspace_id)) ||
        !iot_json_nested_string(request->payload, request->payload_len,
                                "params", "image_id", image_id,
                                sizeof(image_id)) ||
        !iot_json_path3_string(request->payload, request->payload_len,
                               "params", "upload", "url", url,
                               sizeof(url)) ||
        !iot_json_path3_string(request->payload, request->payload_len,
                               "params", "upload", "method", method,
                               sizeof(method)) ||
        !iot_json_path3_string(request->payload, request->payload_len,
                               "params", "upload", "expires_at", expires_at,
                               sizeof(expires_at)) ||
        !iot_json_path3_value(request->payload, request->payload_len,
                              "params", "upload", "headers", headers_json,
                              sizeof(headers_json))) {
        return iot_queue_camera_error(device, request,
                                      "invalid camera capture params");
    }
    content_type_ok =
        iot_json_path4_string(request->payload, request->payload_len,
                              "params", "upload", "headers", "Content-Type",
                              content_type, sizeof(content_type)) ||
        iot_json_path4_string(request->payload, request->payload_len,
                              "params", "upload", "headers", "content-type",
                              content_type, sizeof(content_type));
    if (capture_id[0] == '\0' || image_id[0] == '\0' ||
        workspace_id[0] == '\0' || url[0] == '\0' || expires_at[0] == '\0' ||
        strcmp(device_id, device->device_id) != 0 ||
        strcmp(method, "PUT") != 0 || !content_type_ok ||
        strcmp(content_type, "image/jpeg") != 0 ||
        (strncmp(url, "http://", 7) != 0 &&
         strncmp(url, "https://", 8) != 0)) {
        return iot_queue_camera_error(device, request,
                                      "camera capture params do not match fixture contract");
    }
    if (strcmp(device->capture_id, capture_id) == 0 &&
        device->camera_phase != CAMERA_IDLE) {
        observer target;
        if (!iot_add_camera_observer(device, request) ||
            !iot_json_escape(capture_id, escaped_capture_id,
                             sizeof(escaped_capture_id)) ||
            !iot_json_escape(device->camera_runtime_id, escaped_runtime_id,
                             sizeof(escaped_runtime_id))) return false;
        (void)snprintf(target.role, sizeof(target.role), "%s",
                       request->source_role);
        (void)snprintf(target.id, sizeof(target.id), "%s",
                       request->source_id);
        (void)snprintf(result, sizeof(result),
                       "{\"accepted\":\"capture\",\"capture_id\":\"%s\","
                       "\"runtime_id\":\"%s\",\"idempotent\":true}",
                       escaped_capture_id, escaped_runtime_id);
        return iot_queue_camera_response(device, request, result) &&
               iot_emit_camera_to(device, &target);
    }
    if (camera_active(device->camera_phase)) {
        return iot_queue_camera_error(device, request,
                                      "another camera capture is active");
    }
    if (device->action_count == IOT_HOST_ACTION_CAPACITY) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera upload action queue is full");
        return false;
    }
    if (!iot_add_camera_observer(device, request) ||
        !iot_json_escape(capture_id, escaped_capture_id,
                         sizeof(escaped_capture_id)) ||
        !iot_json_escape(device->camera_runtime_id, escaped_runtime_id,
                         sizeof(escaped_runtime_id))) {
        return iot_queue_camera_error(device, request,
                                      "camera observer or capture id is invalid");
    }
    device->capture_counter++;
    device->camera_request_id = request->request_id;
    device->camera_has_request = true;
    (void)snprintf(device->capture_id, sizeof(device->capture_id), "%s",
                   capture_id);
    (void)snprintf(device->image_id, sizeof(device->image_id), "%s", image_id);
    (void)snprintf(device->workspace_id, sizeof(device->workspace_id), "%s",
                   workspace_id);
    (void)snprintf(device->placement_revision,
                   sizeof(device->placement_revision), "placement-%" PRIu64,
                   device->capture_counter);
    device->captured_at[0] = '\0';
    device->camera_reason_code[0] = '\0';
    device->camera_reason_message[0] = '\0';
    device->camera_reason_retryable = false;
    device->camera_phase = CAMERA_CAPTURING;
    (void)snprintf(result, sizeof(result),
                   "{\"accepted\":\"capture\",\"capture_id\":\"%s\","
                   "\"runtime_id\":\"%s\"}",
                   escaped_capture_id, escaped_runtime_id);
    if (!iot_queue_camera_response(device, request, result) ||
        !iot_camera_commit(device)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera capture output queue is full");
        return false;
    }
    device->camera_phase = CAMERA_UPLOADING;
    if (!iot_camera_commit(device) ||
        !queue_camera_upload(device, url, headers_json)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera upload output queue is full");
        return false;
    }
    return true;
}

static bool handle_camera_cancel(iot_device *device,
                                 const iot_frame *request,
                                 iot_device_error *error) {
    char capture_id[64];
    char escaped[128];
    char result[256];
    if (!iot_json_nested_string(request->payload, request->payload_len,
                                "params", "capture_id", capture_id,
                                sizeof(capture_id)) ||
        !iot_json_escape(capture_id, escaped, sizeof(escaped))) {
        return iot_queue_camera_error(device, request,
                                      "capture_id is required");
    }
    if (strcmp(capture_id, device->capture_id) != 0 ||
        !camera_active(device->camera_phase)) {
        return iot_queue_camera_error(device, request,
                                      "capture is not active");
    }
    device->camera_phase = CAMERA_CANCELLED;
    (void)snprintf(result, sizeof(result),
                   "{\"accepted\":\"cancel\",\"capture_id\":\"%s\"}",
                   escaped);
    if (!iot_queue_camera_response(device, request, result) ||
        !iot_camera_commit(device)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera cancel output queue is full");
        return false;
    }
    return true;
}

static bool handle_camera_status(iot_device *device,
                                 const iot_frame *request,
                                 iot_device_error *error) {
    observer target;
    if (!iot_add_camera_observer(device, request)) {
        return iot_queue_camera_error(device, request,
                                      "camera observer capacity reached");
    }
    (void)snprintf(target.role, sizeof(target.role), "%s",
                   request->source_role);
    (void)snprintf(target.id, sizeof(target.id), "%s", request->source_id);
    if (!iot_queue_camera_response(device, request,
                                   "{\"accepted\":\"get_status\"}") ||
        !iot_emit_camera_to(device, &target)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera status output queue is full");
        return false;
    }
    return true;
}

iot_device *iot_device_new(const char *config_json, iot_device_error *error) {
    double time_scale = 20.0;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (config_json == NULL || config_json[0] == '\0') {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "config_json must not be empty");
        return NULL;
    }
    if (singleton_live) {
        iot_set_error(error, IOT_DEVICE_STATUS_SDK_ERROR,
                  "only one iot_device instance is supported");
        return NULL;
    }
    memset(&singleton, 0, sizeof(singleton));
    if (!iot_json_root_string((const uint8_t *)config_json,
                              strlen(config_json), "device_id",
                              singleton.device_id,
                              sizeof(singleton.device_id))) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_CONFIG,
                  "config.device_id is required");
        return NULL;
    }
    if (!iot_json_root_string((const uint8_t *)config_json,
                              strlen(config_json), "runtime_id",
                              singleton.runtime_id,
                              sizeof(singleton.runtime_id))) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_CONFIG,
                  "config.runtime_id is required");
        return NULL;
    }
    if (iot_json_root_number((const uint8_t *)config_json,
                             strlen(config_json), "time_scale", &time_scale) &&
        (!(time_scale > 0.0) || time_scale > 1000.0)) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_CONFIG,
                  "time_scale must be in (0, 1000]");
        return NULL;
    }
    singleton.time_scale = time_scale;
    singleton.phase = JOB_EMPTY;
    singleton.camera_phase = CAMERA_IDLE;
    singleton.homing_phase = HOMING_UNKNOWN;
    (void)snprintf(singleton.camera_id, sizeof(singleton.camera_id),
                   "camera-%s", singleton.device_id);
    (void)snprintf(singleton.camera_runtime_id,
                   sizeof(singleton.camera_runtime_id), "camera-%s",
                   singleton.runtime_id);
    (void)snprintf(singleton.placement_revision,
                   sizeof(singleton.placement_revision), "unconfirmed");
    singleton_live = true;
    return &singleton;
}

void iot_device_free(iot_device *device) {
    if (device == &singleton) {
        memset(&singleton, 0, sizeof(singleton));
        singleton_live = false;
    }
}

bool iot_device_feed_rx(iot_device *device, const uint8_t *frame_json,
                        size_t frame_len, iot_device_error *error) {
    iot_frame request;
    bool ok;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || frame_json == NULL) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device and bounded frame are required");
        return false;
    }
    if (iot_frame_decode(frame_json, frame_len, &request) !=
            IOT_DEVICE_STATUS_OK ||
        request.kind != IOT_FRAME_REQ ||
        strcmp(request.target_role, "device") != 0 ||
        strcmp(request.source_role, "client") != 0 || !request.has_method) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_FRAME,
                  "inbound request frame is invalid for this device");
        return false;
    }
    if (strncmp(request.method, "device.camera.", 14) == 0) {
        if (strcmp(request.target_id, device->camera_id) != 0) {
            iot_set_error(error, IOT_DEVICE_STATUS_INVALID_FRAME,
                          "camera request target does not match camera identity");
            return false;
        }
    } else if (strcmp(request.target_id, device->device_id) != 0) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_FRAME,
                      "request target does not match device identity");
        return false;
    }
    if (strcmp(request.method, "device.job.download") == 0) {
        ok = handle_download(device, &request, error);
    } else if (strcmp(request.method, "device.job.load") == 0) {
        ok = handle_load(device, &request, error);
    } else if (strcmp(request.method, "device.job.start") == 0) {
        ok = handle_start(device, &request);
    } else if (strcmp(request.method, "device.job.cancel") == 0) {
        ok = handle_cancel(device, &request, error);
    } else if (strcmp(request.method, "device.jog.start") == 0) {
        ok = handle_jog_start(device, &request, request.payload,
                              request.payload_len);
    } else if (strcmp(request.method, "device.jog.stop") == 0) {
        ok = handle_jog_stop(device, &request, request.payload,
                             request.payload_len);
    } else if (strcmp(request.method, "device.device.get_status") == 0) {
        ok = handle_status(device, &request, error);
    } else if (strcmp(request.method, "device.device.home") == 0) {
        ok = handle_home(device, &request, error);
    } else if (strcmp(request.method, "device.camera.capture") == 0) {
        ok = handle_camera_capture(device, &request, error);
    } else if (strcmp(request.method, "device.camera.cancel") == 0) {
        ok = handle_camera_cancel(device, &request, error);
    } else if (strcmp(request.method, "device.camera.get_status") == 0) {
        ok = handle_camera_status(device, &request, error);
    } else {
        ok = strncmp(request.method, "device.camera.", 14) == 0
                 ? iot_queue_camera_error(
                       device, &request,
                       "method is not implemented by virtual camera runtime")
                 : iot_queue_error(
                       device, &request,
                       "method is not implemented by virtual runtime");
    }
    if (!ok && error != NULL && error->code == IOT_DEVICE_STATUS_OK) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL, "output queue is full");
    }
    return ok;
}

static void advance_jog(iot_device *device, uint64_t elapsed_ms) {
    double delta = device->jog_direction * device->jog_feedrate *
                   (double)elapsed_ms / 60000.0;
    if (device->jog_axis == 'x') device->x += delta;
    else if (device->jog_axis == 'y') device->y += delta;
    else if (device->jog_axis == 'z') device->z += delta;
}

static void advance_job(iot_device *device, double elapsed_ms) {
    while (elapsed_ms > 0.0 && device->segment_index < device->plan.count) {
        iot_motion_segment *segment =
            &device->plan.segments[device->segment_index];
        double remaining = (double)segment->duration_ms -
                           device->segment_elapsed_ms;
        double step = elapsed_ms < remaining ? elapsed_ms : remaining;
        double ratio;
        device->segment_elapsed_ms += step;
        device->processed_ms += step;
        elapsed_ms -= step;
        ratio = device->segment_elapsed_ms / (double)segment->duration_ms;
        device->x = segment->start_x + (segment->end_x - segment->start_x) * ratio;
        device->y = segment->start_y + (segment->end_y - segment->start_y) * ratio;
        device->z = segment->start_z + (segment->end_z - segment->start_z) * ratio;
        if (device->segment_elapsed_ms >= (double)segment->duration_ms) {
            device->segment_index++;
            device->segment_elapsed_ms = 0.0;
        }
    }
    if (device->plan.duration_ms > 0) {
        double percent = device->processed_ms * 100.0 /
                         (double)device->plan.duration_ms;
        device->percent = (unsigned)(percent > 100.0 ? 100.0 : percent);
    }
}

bool iot_device_tick(iot_device *device, uint64_t now_ms,
                     iot_device_error *error) {
    uint64_t elapsed;
    bool emit = false;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device)) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device is required");
        return false;
    }
    if (!device->has_tick) {
        device->has_tick = true;
        device->last_tick_ms = now_ms;
        device->last_emit_ms = now_ms;
        return true;
    }
    if (now_ms < device->last_tick_ms) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "monotonic time moved backwards");
        return false;
    }
    elapsed = now_ms - device->last_tick_ms;
    device->last_tick_ms = now_ms;
    iot_expire_observers(device, elapsed);
    if (device->homing_phase == HOMING_ACTIVE && elapsed > 0) {
        device->homing_elapsed_ms += elapsed;
        if (device->homing_elapsed_ms >= HOME_DURATION_MS) {
            device->x = 0.0;
            device->y = 0.0;
            device->z = 0.0;
            device->homing_phase = HOMING_HOMED;
            device->homing_reason[0] = '\0';
            if (device->homing_loaded_job && device->phase == JOB_LOADED)
                device->ready_seq = device->device_seq + 1;
            device->homing_loaded_job = false;
            if (!iot_commit(device, device->phase == JOB_LOADED, true)) {
                iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                              "home completion queue is full");
                return false;
            }
            emit = true;
        }
    } else if (device->jog_active && elapsed > 0) {
        advance_jog(device, elapsed);
        emit = now_ms - device->last_emit_ms >= JOG_EMIT_INTERVAL_MS;
        if (emit && !iot_commit(device, false, true)) {
            iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "jog event queue is full");
            return false;
        }
    } else if (device->phase == JOB_RUNNING && elapsed > 0) {
        advance_job(device, (double)elapsed * device->time_scale);
        if (device->segment_index >= device->plan.count) {
            device->phase = JOB_FINISHED;
            device->percent = 100;
            if (!iot_commit(device, true, true) ||
                !iot_emit_lifecycle(device, "device.job.progress",
                                "{\"percent\":100}") ||
                !iot_emit_lifecycle(device, "device.job.finished", "{}")) {
                iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                          "finished event queue is full");
                return false;
            }
            emit = true;
        } else if (now_ms - device->last_emit_ms >= JOG_EMIT_INTERVAL_MS) {
            char progress[192];
            uint64_t eta = (uint64_t)(((double)device->plan.duration_ms -
                                       device->processed_ms) /
                                      (device->time_scale * 1000.0));
            (void)snprintf(progress, sizeof(progress),
                           "{\"percent\":%u,\"segment\":%zu,"
                           "\"eta\":%" PRIu64 "}",
                           device->percent, device->segment_index, eta);
            if (!iot_commit(device, true, true) ||
                !iot_emit_lifecycle(device, "device.job.progress", progress)) {
                iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                          "progress event queue is full");
                return false;
            }
            emit = true;
        }
    }
    if (emit) {
        device->last_emit_ms = now_ms;
    }
    return true;
}

bool iot_device_poll_host_action(iot_device *device,
                                 iot_device_host_action *out_action,
                                 iot_device_error *error) {
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || out_action == NULL) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                  "device and out_action are required");
        return false;
    }
    memset(out_action, 0, sizeof(*out_action));
    if (device->action_count == 0) {
        return false;
    }
    *out_action = device->actions[device->action_head];
    device->action_head = (device->action_head + 1U) % IOT_HOST_ACTION_CAPACITY;
    device->action_count--;
    return true;
}

bool iot_device_download_progress(iot_device *device, const char *job_id,
                                  uint64_t bytes_received, bool total_known,
                                  uint64_t bytes_total,
                                  iot_device_error *error) {
    char progress[64];
    unsigned percent = 0;
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!same_job(device, job_id, error) || device->phase != JOB_DOWNLOADING ||
        bytes_received < device->bytes_received ||
        (total_known && (bytes_total == 0 || bytes_received > bytes_total))) {
        if (error != NULL && error->code == IOT_DEVICE_STATUS_OK) {
            iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "invalid download progress");
        }
        return false;
    }
    if (total_known) {
        percent = (unsigned)((bytes_received * 100U) / bytes_total);
    }
    if (bytes_received == device->bytes_received &&
        total_known == device->total_known &&
        (!total_known || percent == device->percent)) {
        return true;
    }
    device->bytes_received = bytes_received;
    device->total_known = total_known;
    device->bytes_total = total_known ? bytes_total : 0;
    device->percent = percent;
    if (!iot_commit(device, true, false)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "download progress queue is full");
        return false;
    }
    if (total_known) {
        (void)snprintf(progress, sizeof(progress), "{\"percent\":%u}",
                       percent);
        if (!iot_emit_lifecycle(device, "device.job.download_progress", progress)) {
            iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "download lifecycle queue is full");
            return false;
        }
    }
    return true;
}

bool iot_device_download_complete(iot_device *device, const char *job_id,
                                  iot_device_error *error) {
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!same_job(device, job_id, error) || device->phase != JOB_DOWNLOADING) {
        return false;
    }
    device->phase = JOB_DOWNLOADED;
    if (device->total_known) {
        device->bytes_received = device->bytes_total;
    } else {
        device->bytes_total = device->bytes_received;
        device->total_known = true;
    }
    device->percent = 100;
    if (!iot_commit(device, true, false) ||
        !iot_emit_lifecycle(device, "device.job.download_progress",
                        "{\"percent\":100}")) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "download complete queue is full");
        return false;
    }
    return true;
}

bool iot_device_download_failed(iot_device *device, const char *job_id,
                                const char *reason,
                                iot_device_error *error) {
    char escaped[512];
    char params[640];
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!same_job(device, job_id, error) || reason == NULL ||
        !iot_json_escape(reason, escaped, sizeof(escaped))) {
        return false;
    }
    device->phase = JOB_FAILED;
    (void)snprintf(device->failure_reason, sizeof(device->failure_reason),
                   "%s", reason);
    (void)snprintf(params, sizeof(params), "{\"reason\":\"%s\"}",
                   escaped);
    if (!iot_commit(device, true, false) ||
        !iot_emit_lifecycle(device, "device.job.failed", params)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "download failure queue is full");
        return false;
    }
    return true;
}

bool iot_device_load_gcode(iot_device *device, const char *job_id,
                           const uint8_t *gcode, size_t gcode_len,
                           iot_device_error *error) {
    char parse_error[256];
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!same_job(device, job_id, error) || device->phase != JOB_LOADING ||
        gcode == NULL) {
        return false;
    }
    if (!iot_gcode_parse(gcode, gcode_len, &device->plan, parse_error,
                         sizeof(parse_error))) {
        return iot_device_download_failed(device, job_id, parse_error, error);
    }
    device->phase = JOB_LOADED;
    device->percent = 100;
    device->segment_index = 0;
    device->segment_elapsed_ms = 0.0;
    device->processed_ms = 0.0;
    if (!iot_commit(device, true, false)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                  "loaded state queue is full");
        return false;
    }
    return true;
}

bool iot_device_home_failed(iot_device *device, const char *reason,
                            iot_device_error *error) {
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || reason == NULL || reason[0] == '\0' ||
        device->homing_phase != HOMING_ACTIVE) {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "active home and non-empty reason are required");
        return false;
    }
    (void)snprintf(device->homing_reason, sizeof(device->homing_reason), "%s",
                   reason);
    device->homing_phase = HOMING_FAILED;
    device->homing_loaded_job = false;
    if (!iot_commit(device, device->phase == JOB_LOADED, true)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "home failure queue is full");
        return false;
    }
    return true;
}

bool iot_device_camera_upload_complete(iot_device *device,
                                       const char *capture_id,
                                       const char *captured_at,
                                       iot_device_error *error) {
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || capture_id == NULL || captured_at == NULL ||
        strcmp(capture_id, device->capture_id) != 0 ||
        device->camera_phase != CAMERA_UPLOADING || captured_at[0] == '\0') {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "camera upload completion is not active");
        return false;
    }
    (void)snprintf(device->captured_at, sizeof(device->captured_at), "%s",
                   captured_at);
    device->camera_phase = CAMERA_READY;
    if (!iot_camera_commit(device) || !iot_emit_camera_captured(device)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera ready output queue is full");
        return false;
    }
    return true;
}

bool iot_device_camera_upload_failed(iot_device *device,
                                     const char *capture_id,
                                     const char *code,
                                     const char *message,
                                     bool retryable,
                                     iot_device_error *error) {
    iot_set_error(error, IOT_DEVICE_STATUS_OK, "");
    if (!live(device) || capture_id == NULL || code == NULL ||
        message == NULL || strcmp(capture_id, device->capture_id) != 0 ||
        device->camera_phase != CAMERA_UPLOADING || code[0] == '\0' ||
        message[0] == '\0') {
        iot_set_error(error, IOT_DEVICE_STATUS_INVALID_ARGUMENT,
                      "camera upload failure is not active");
        return false;
    }
    (void)snprintf(device->camera_reason_code,
                   sizeof(device->camera_reason_code), "%s", code);
    (void)snprintf(device->camera_reason_message,
                   sizeof(device->camera_reason_message), "%s", message);
    device->camera_reason_retryable = retryable;
    device->camera_phase = CAMERA_FAILED;
    if (!iot_camera_commit(device)) {
        iot_set_error(error, IOT_DEVICE_STATUS_QUEUE_FULL,
                      "camera failure output queue is full");
        return false;
    }
    return true;
}
