#include "iot_device.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void require(int condition, const char *message) {
    if (!condition) {
        fprintf(stderr, "FAIL runtime: %s\n", message);
        exit(1);
    }
}

static size_t count_occurrences(const char *text, const char *needle) {
    size_t count = 0;
    size_t length = strlen(needle);
    while ((text = strstr(text, needle)) != NULL) {
        count++;
        text += length;
    }
    return count;
}

static void feed_source_target(iot_device *device, const char *source_id,
                               const char *target_id, uint64_t request_id,
                               const char *method, const char *params) {
    char frame[4096];
    iot_device_error error;
    int length = snprintf(
        frame, sizeof(frame),
        "{\"source\":{\"role\":\"client\",\"id\":\"%s\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"%s\"},"
        "\"kind\":\"req\",\"request_id\":%llu,"
        "\"payload\":{\"request_id\":%llu,\"method\":\"%s\","
        "\"params\":%s}}",
        source_id, target_id, (unsigned long long)request_id,
        (unsigned long long)request_id, method, params);
    require(length > 0 && (size_t)length < sizeof(frame), "request encode");
    if (!iot_device_feed_rx(device, (const uint8_t *)frame, (size_t)length,
                            &error)) {
        fprintf(stderr, "request %llu %s failed: %.*s\n",
                (unsigned long long)request_id, method,
                (int)error.message.len, error.message.data);
        require(0, "request feed");
    }
}

static void feed_target(iot_device *device, const char *target_id,
                        uint64_t request_id, const char *method,
                        const char *params) {
    feed_source_target(device, "isolated-app", target_id, request_id, method,
                       params);
}

static void feed(iot_device *device, uint64_t request_id, const char *method,
                 const char *params) {
    feed_target(device, "isolated-device", request_id, method, params);
}

static void feed_raw(iot_device *device, const char *frame) {
    iot_device_error error;
    require(iot_device_feed_rx(device, (const uint8_t *)frame, strlen(frame),
                               &error),
            "raw request feed");
}

static void reject_raw(iot_device *device, const char *frame) {
    iot_device_error error;
    require(!iot_device_feed_rx(device, (const uint8_t *)frame, strlen(frame),
                                &error),
            "invalid raw request rejected");
    require(error.code == IOT_DEVICE_STATUS_INVALID_FRAME,
            "invalid raw request status");
}

static size_t drain(iot_device *device, char *all, size_t capacity) {
    iot_device_error error;
    iot_device_bytes frame;
    size_t used = 0;
    size_t count = 0;
    all[0] = '\0';
    while (iot_device_poll_tx(device, &frame, &error)) {
        require(frame.len + used + 2 < capacity, "drain buffer capacity");
        memcpy(all + used, frame.data, frame.len);
        used += frame.len;
        all[used++] = '\n';
        all[used] = '\0';
        count++;
    }
    require(error.code == IOT_DEVICE_STATUS_OK, "poll tx error");
    return count;
}

static void snapshot(iot_device *device, char *out, size_t capacity) {
    iot_device_error error;
    size_t length = 0;
    require(iot_device_snapshot_json(device, (uint8_t *)out, capacity,
                                     &length, &error),
            "snapshot");
    out[length] = '\0';
}

static void read_ready_seq(const char *state, char seq[21]) {
    const char *prefix = "\"ready_seq\":\"";
    const char *value = strstr(state, prefix);
    size_t digits;
    require(value != NULL, "ready projection includes a sequence");
    value += strlen(prefix);
    digits = strspn(value, "0123456789");
    require(digits > 0 && digits < 21 && value[digits] == '"',
            "readiness sequence is a decimal string");
    memcpy(seq, value, digits);
    seq[digits] = '\0';
}

static void start_guarded(iot_device *device, uint64_t id, const char *runtime,
                          const char *job, const char *ready_seq) {
    char params[192];
    (void)snprintf(params, sizeof(params),
                   "{\"runtime_id\":\"%s\",\"job_id\":\"%s\",\"ready_seq\":\"%s\"}",
                   runtime, job, ready_seq);
    feed(device, id, "device.job.start", params);
}

static void home_loaded_job(iot_device *device, uint64_t id, uint64_t now_ms,
                            char *output, size_t capacity, char ready_seq[21]) {
    iot_device_error error;
    feed(device, id, "device.device.home", "{}");
    (void)drain(device, output, capacity);
    require(strstr(output, "\"ready_seq\":null,\"reason\":\"homing\"") != NULL,
            "home acceptance leaves job blocked");
    require(iot_device_tick(device, now_ms, &error), "loaded job home completes");
    (void)drain(device, output, capacity);
    require(strstr(output, "\"homing\":\"homed\"") != NULL,
            "ready job also projects independent homed position");
    read_ready_seq(output, ready_seq);
}

static uint8_t *read_file(const char *path, size_t *length) {
    FILE *file = fopen(path, "rb");
    uint8_t *bytes;
    long size;
    require(file != NULL, "open maker sample");
    require(fseek(file, 0, SEEK_END) == 0, "seek maker sample");
    size = ftell(file);
    require(size > 0, "maker sample size");
    require(fseek(file, 0, SEEK_SET) == 0, "rewind maker sample");
    bytes = malloc((size_t)size);
    require(bytes != NULL, "allocate maker sample");
    require(fread(bytes, 1, (size_t)size, file) == (size_t)size,
            "read maker sample");
    require(fclose(file) == 0, "close maker sample");
    *length = (size_t)size;
    return bytes;
}

static void check_observer_leases(char *output, size_t capacity) {
    iot_device_error error;
    iot_device *device = iot_device_new(
        "{\"device_id\":\"isolated-device\",\"runtime_id\":\"boot-leases\"}",
        &error);
    unsigned index;
    require(device != NULL, "observer lease device creation");
    require(iot_device_tick(device, 10000, &error), "initial lease clock");

    for (index = 0; index < 8; index++) {
        char client[32];
        (void)snprintf(client, sizeof(client), "observer-%u", index);
        feed_source_target(device, client, "isolated-device", 100 + index,
                           "device.device.get_status", "{}");
        require(drain(device, output, capacity) == 3,
                "observer gets response and both authoritative snapshots");
        feed_source_target(device, client, "camera-isolated-device",
                           200 + index, "device.camera.get_status", "{}");
        require(drain(device, output, capacity) == 2,
                "camera observer gets response and snapshot");
    }
    require(iot_device_tick(device, 309999, &error), "before idle expiry");
    feed_source_target(device, "new-observer", "isolated-device", 301,
                       "device.device.get_status", "{}");
    require(drain(device, output, capacity) == 1 &&
            strstr(output, "observer capacity reached") != NULL,
            "unexpired observers keep their slots");
    feed_source_target(device, "observer-0", "isolated-device", 302,
                       "device.device.get_status", "{}");
    require(drain(device, output, capacity) == 3,
            "full table permits an existing client to renew");

    feed_source_target(device, "observer-0", "isolated-device", 303,
                       "device.device.home", "{}");
    require(drain(device, output, capacity) == 9,
            "all unexpired observers receive homing start");
    require(iot_device_tick(device, 610000, &error),
            "terminal tick after nominal lease expiry");
    require(drain(device, output, capacity) == 8 &&
            count_occurrences(output, "\"homing\":\"homed\"") == 8,
            "in-flight operation keeps every observer through terminal state");
    feed_source_target(device, "new-observer", "camera-isolated-device", 304,
                       "device.camera.get_status", "{}");
    require(drain(device, output, capacity) == 2,
            "machine activity does not hold expired camera observers");

    require(iot_device_tick(device, 610001, &error), "exact idle boundary");
    feed_source_target(device, "new-observer", "isolated-device", 305,
                       "device.device.get_status", "{}");
    require(drain(device, output, capacity) == 3 &&
            count_occurrences(output, "\"runtime_id\":\"boot-leases\"") == 2 &&
            strstr(output, "\"phase\":\"empty\"") != NULL &&
            strstr(output, "\"homing\":\"homed\"") != NULL,
            "replacement gets same runtime, job and position after expiry");
    feed_source_target(device, "new-observer", "isolated-device", 306,
                       "device.device.home", "{}");
    require(drain(device, output, capacity) == 3 &&
            strstr(output, "\"id\":\"observer-0\"") != NULL &&
            strstr(output, "\"id\":\"observer-1\"") == NULL,
            "only renewed and replacement observers receive later events");
    iot_device_free(device);
}

int main(int argc, char **argv) {
    static char output[300000];
    static char state[4096];
    static const uint8_t standard_gcode[] =
        "; Cavo standard\n"
        "G21 ; millimeters\n"
        "G90 ; absolute positioning\n"
        "M5\nM8\n"
        "G0 X0 Y0\n"
        "M3 S650\n"
        "G1 X2 Y0 F1200\n"
        "M5\nM9\n"
        "G0 X0 Y0\n";
    static const uint8_t surface_engraving_gcode[] =
        "; Cavo virtual runtime profile; not validated on physical hardware\n"
        "; plan surface-engraving-contract\n"
        "G21\n"
        "G90\n"
        "M5\n"
        "G0 X1 Y1\n"
        "M3 S300\n"
        "G1 X8 Y1 F900\n"
        "G1 X8 Y8 F900\n"
        "M5\n"
        "G0 X0 Y0\n";
    iot_device_error error;
    iot_device_host_action action;
    iot_device *device;
    iot_device *download_observer_device;
    uint8_t *maker_sample;
    size_t maker_sample_length;
    require(argc == 2, "maker sample path argument");
    maker_sample = read_file(argv[1], &maker_sample_length);
    check_observer_leases(output, sizeof(output));

    download_observer_device = iot_device_new(
        "{\"device_id\":\"isolated-device\","
        "\"runtime_id\":\"boot-download-observer\",\"time_scale\":100}",
        &error);
    require(download_observer_device != NULL,
            "download observer device creation");
    feed_source_target(download_observer_device, "download-only-app",
                       "isolated-device", 1, "device.job.download",
                       "{\"file_url\":\"http://127.0.0.1/job.gcode\"}");
    require(drain(download_observer_device, output, sizeof(output)) == 3,
            "download registers source and returns complete state");
    require(strstr(output, "device.job.state") != NULL &&
                strstr(output, "device.jog.position") != NULL,
            "download source receives job and position state without status");
    require(strstr(output, "\"runtime_id\":\"boot-download-observer\"") !=
                NULL,
            "download state identifies the new runtime");
    require(count_occurrences(
                output,
                "\"target\":{\"role\":\"client\","
                "\"id\":\"download-only-app\"}") == 3,
            "all download outputs return to the requesting source");
    require(iot_device_poll_host_action(download_observer_device, &action,
                                        &error),
            "download observer host action");
    require(iot_device_download_complete(download_observer_device,
                                         "boot-download-observer-job-1",
                                         &error),
            "download observer completion");
    require(drain(download_observer_device, output, sizeof(output)) == 2,
            "download observer receives completion state and lifecycle");
    require(strstr(output, "\"phase\":\"downloaded\"") != NULL &&
                count_occurrences(
                    output,
                    "\"target\":{\"role\":\"client\","
                    "\"id\":\"download-only-app\"}") == 2,
            "download completion reaches the requesting source");
    iot_device_free(download_observer_device);

    device = iot_device_new(
        "{\"device_id\":\"isolated-device\","
        "\"runtime_id\":\"boot-test\",\"time_scale\":100}",
        &error);
    require(device != NULL, "device creation");
    require(iot_device_tick(device, 0, &error), "initial tick");

    feed(device, 1, "device.device.get_status", "{}");
    require(drain(device, output, sizeof(output)) == 3, "status output count");
    require(strstr(output, "device.job.state") != NULL, "job snapshot event");
    require(strstr(output, "device.jog.position") != NULL,
            "position snapshot event");
    require(strstr(output, "\"homing\":\"unknown\"") != NULL,
            "home state starts unknown after boot");

    feed_target(device, "camera-isolated-device", 20,
                "device.camera.get_status", "{}");
    require(drain(device, output, sizeof(output)) == 2,
            "camera status output count");
    require(strstr(output, "device.camera.state") != NULL,
            "camera snapshot event");
    require(strstr(output, "\"phase\":\"idle\"") != NULL,
            "camera starts idle");
    require(strstr(output, "\"source\":{\"role\":\"device\","
                           "\"id\":\"camera-isolated-device\"}") != NULL,
            "camera uses independent frame identity");

    feed_target(
        device, "camera-isolated-device", 21, "device.camera.capture",
        "{\"capture_id\":\"cap-1\",\"device_id\":\"isolated-device\","
        "\"workspace_id\":\"bed-main\",\"image_id\":\"owner/object-1\","
        "\"upload\":{\"url\":\"https://objects.example/upload\","
        "\"method\":\"PUT\",\"headers\":{"
        "\"Content-Type\":\"image/jpeg\",\"x-amz-meta-test\":\"1\"},"
        "\"expires_at\":\"2026-11-08T12:00:00Z\"}}");
    require(drain(device, output, sizeof(output)) == 3,
            "capture response and two state commits");
    require(strstr(output, "\"phase\":\"capturing\"") != NULL,
            "capture enters capturing");
    require(strstr(output, "\"phase\":\"uploading\"") != NULL,
            "capture enters uploading");
    require(strstr(output, "\"phase\":\"ready\"") == NULL,
            "capture is not ready before PUT success");
    require(iot_device_poll_host_action(device, &action, &error),
            "camera upload host action");
    require(action.kind == IOT_DEVICE_HOST_ACTION_UPLOAD_CAMERA,
            "camera upload action kind");
    require(strcmp(action.capture_id, "cap-1") == 0,
            "camera upload capture id");
    require(strcmp(action.image_id, "owner/object-1") == 0,
            "camera upload image id");
    require(strcmp(action.fixture_id, "bed-main-v1") == 0,
            "camera upload fixture id");
    require(strstr(action.headers_json, "x-amz-meta-test") != NULL,
            "camera upload preserves signed headers");
    require(iot_device_camera_upload_complete(
                device, "cap-1", "2026-11-08T11:59:42Z", &error),
            "camera upload complete");
    require(drain(device, output, sizeof(output)) == 2,
            "ready state and captured event");
    require(strstr(output, "\"phase\":\"ready\"") != NULL,
            "PUT success reaches ready");
    require(strstr(output, "device.camera.captured") != NULL,
            "PUT success emits captured");
    require(strstr(output,
                   "3cf756156ea37edf16f236a46fb4b8e8e18656e446ad543ceb466453a80afc31")
                != NULL,
            "ready state reports fixture hash");
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"camera\":{") != NULL,
            "runtime snapshot includes camera");
    require(strstr(state, "\"phase\":\"ready\"") != NULL,
            "runtime snapshot includes camera ready");

    feed_source_target(device, "second-app", "camera-isolated-device", 1,
                       "device.camera.get_status", "{}");
    require(drain(device, output, sizeof(output)) == 2,
            "second camera observer receives status snapshot");

    feed_target(device, "camera-isolated-device", 22,
                "device.camera.capture",
                "{\"capture_id\":\"cap-1\","
                "\"device_id\":\"isolated-device\","
                "\"workspace_id\":\"bed-main\","
                "\"image_id\":\"owner/object-1\",\"upload\":{"
                "\"url\":\"https://objects.example/upload\","
                "\"method\":\"PUT\",\"headers\":{"
                "\"Content-Type\":\"image/jpeg\"},"
                "\"expires_at\":\"2026-11-08T12:00:00Z\"}}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"idempotent\":true") != NULL,
            "duplicate capture id is idempotent");
    require(strstr(output, "second-app") == NULL,
            "idempotent retry snapshot returns to its request source");
    require(!iot_device_poll_host_action(device, &action, &error) &&
                error.code == IOT_DEVICE_STATUS_OK,
            "duplicate capture does not upload twice");

    feed_target(device, "camera-isolated-device", 23,
                "device.camera.capture",
                "{\"capture_id\":\"cap-2\","
                "\"device_id\":\"isolated-device\","
                "\"workspace_id\":\"bed-main\","
                "\"image_id\":\"owner/object-2\",\"upload\":{"
                "\"url\":\"https://objects.example/expired\","
                "\"method\":\"PUT\",\"headers\":{"
                "\"Content-Type\":\"image/jpeg\"},"
                "\"expires_at\":\"2026-11-08T12:00:00Z\"}}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "failed capture upload action");
    require(iot_device_camera_upload_failed(
                device, "cap-2", "upload_expired", "presigned PUT expired",
                true, &error),
            "camera upload failure callback");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"failed\"") != NULL,
            "camera upload failure is visible");
    require(strstr(output, "\"code\":\"upload_expired\"") != NULL,
            "camera failure has structured code");
    require(strstr(output, "\"retryable\":true") != NULL,
            "camera failure preserves retryability");

    feed_target(device, "camera-isolated-device", 24,
                "device.camera.capture",
                "{\"capture_id\":\"cap-3\","
                "\"device_id\":\"isolated-device\","
                "\"workspace_id\":\"bed-main\","
                "\"image_id\":\"owner/object-3\",\"upload\":{"
                "\"url\":\"https://objects.example/cancel\","
                "\"method\":\"PUT\",\"headers\":{"
                "\"Content-Type\":\"image/jpeg\"},"
                "\"expires_at\":\"2026-11-08T12:00:00Z\"}}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "cancelled capture upload action");
    feed_target(device, "camera-isolated-device", 25,
                "device.camera.cancel", "{\"capture_id\":\"cap-3\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"cancelled\"") != NULL,
            "camera cancel reaches terminal state");
    require(!iot_device_camera_upload_complete(
                device, "cap-3", "2026-11-08T12:01:00Z", &error),
            "late upload success cannot replace cancelled state");
    require(error.code == IOT_DEVICE_STATUS_INVALID_ARGUMENT,
            "late upload callback is rejected explicitly");

    feed_raw(
        device,
        "{\"source\":{\"role\":\"client\",\"id\":\"isolated-app\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"isolated-device\"},"
        "\"kind\":\"req\",\"request_id\":90,\"axis\":\"x\","
        "\"direction\":\"+\",\"feedrate\":600,"
        "\"payload\":{\"request_id\":90,\"method\":\"device.jog.start\","
        "\"params\":{}}}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "outer fields cannot satisfy params");

    feed(device, 91, "device.jog.start",
         "{\"axis\":\"x\",\"axis\":\"y\",\"direction\":\"+\","
         "\"feedrate\":600}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "duplicate direct params are rejected");

    feed(device, 92, "device.jog.start",
         "{\"nested\":{\"axis\":\"x\"},\"direction\":\"+\","
         "\"feedrate\":600}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "nested fields cannot satisfy direct params");

    reject_raw(
        device,
        "{\"source\":{\"role\":\"client\",\"id\":\"isolated-app\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"isolated-device\"},"
        "\"kind\":\"req\",\"request_id\":93,"
        "\"payload\":{\"request_id\":93,\"method\":\"device.jog.start\","
        "\"method\":\"device.jog.stop\",\"params\":{}}}");
    reject_raw(
        device,
        "{\"source\":{\"role\":\"client\",\"id\":\"isolated-app\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"isolated-device\"},"
        "\"kind\":\"req\",\"request_id\":94,"
        "\"payload\":{\"request_id\":94,"
        "\"method\":\"device.jog.start\\u0000ignored\",\"params\":{}}}");

    feed(device, 2, "device.jog.start",
         "{\"axis\":\"x\",\"direction\":\"+\",\"feedrate\":600}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_tick(device, 100, &error), "jog tick");
    (void)drain(device, output, sizeof(output));
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"x\":1.000000") != NULL,
            "jog integrates elapsed time");
    feed(device, 30, "device.device.home", "{}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "home rejects active jog motion");
    feed(device, 3, "device.jog.stop", "{\"axis\":\"x\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_tick(device, 300, &error), "stopped tick");
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"x\":1.000000") != NULL,
            "jog stop freezes position");

    feed(device, 31, "device.device.home", "{\"unexpected\":true}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "home requires empty params");
    feed(device, 32, "device.device.home", "{}");
    require(drain(device, output, sizeof(output)) == 2,
            "home response and homing state");
    require(strstr(output, "\"accepted\":\"home\"") != NULL,
            "home response is accepted only");
    require(strstr(output, "\"homing\":\"homing\"") != NULL,
            "home enters authoritative homing state");
    require(iot_device_tick(device, 799, &error), "home in-progress tick");
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"homing\":\"homing\"") != NULL &&
                strstr(state, "\"x\":1.000000") != NULL,
            "home does not zero coordinates before completion");
    require(iot_device_tick(device, 800, &error), "home completion tick");
    require(drain(device, output, sizeof(output)) == 1,
            "home completion state event");
    require(strstr(output, "\"homing\":\"homed\"") != NULL &&
                strstr(output, "\"x\":0.000000") != NULL,
            "completed simulated home commits homed zero");

    feed(device, 33, "device.device.home", "{}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_home_failed(device, "simulated limit unavailable",
                                   &error),
            "home failure callback");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"homing\":\"failed\"") != NULL &&
                strstr(output, "simulated limit unavailable") != NULL,
            "home failure is authoritative and structured");
    feed(device, 34, "device.device.home", "{}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_tick(device, 1300, &error), "home retry completes");
    (void)drain(device, output, sizeof(output));

    feed(device, 4, "device.job.download",
         "{\"file_url\":\"http://127.0.0.1/job.gcode\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"job_id\":\"boot-test-job-1\"") != NULL,
            "download response includes job id");
    require(iot_device_poll_host_action(device, &action, &error),
            "download host action");
    require(action.kind == IOT_DEVICE_HOST_ACTION_DOWNLOAD,
            "download action kind");
    require(strcmp(action.job_id, "boot-test-job-1") == 0,
            "download action job id");
    require(iot_device_download_progress(device, "boot-test-job-1", 5, false, 0,
                                         &error),
            "indeterminate progress");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"mode\":\"indeterminate\"") != NULL,
            "unknown length stays indeterminate");
    require(strstr(output, "\"bytes_received\":5") != NULL,
            "unknown length reports received bytes");
    require(strstr(output, "download_progress") == NULL,
            "unknown length does not fabricate percentage event");
    require(iot_device_download_complete(device, "boot-test-job-1", &error),
            "download complete");
    (void)drain(device, output, sizeof(output));

    feed(device, 35, "device.job.load", "{\"job_id\":\"wrong-job\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "load rejects a mismatched job id");
    feed(device, 5, "device.job.load",
         "{\"job_id\":\"boot-test-job-1\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loading\"") != NULL,
            "loading phase is explicit");
    require(strstr(output, "\"accepted\":\"load\","
                           "\"job_id\":\"boot-test-job-1\"") != NULL,
            "guarded load echoes current job id");
    require(iot_device_poll_host_action(device, &action, &error),
            "load host action");
    require(action.kind == IOT_DEVICE_HOST_ACTION_LOAD_GCODE,
            "load action kind");
    require(iot_device_load_gcode(device, "boot-test-job-1", standard_gcode,
                                  sizeof(standard_gcode) - 1, &error),
            "standard maker gcode load");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loaded\"") != NULL,
            "loaded phase");

    feed(device, 36, "device.job.start", "{\"job_id\":\"boot-test-job-1\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "start_guard_required") != NULL,
            "start rejects a legacy request without a readiness guard");
    start_guarded(device, 90, "boot-test", "boot-test-job-1", "1");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "home_required") != NULL,
            "home before load does not prepare this job");
    feed(device, 91, "device.device.home", "{}");
    (void)drain(device, output, sizeof(output));
    start_guarded(device, 92, "boot-test", "boot-test-job-1", "1");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"message\":\"homing\"") != NULL,
            "home ACK does not permit start");
    require(iot_device_home_failed(device, "simulated limit unavailable", &error),
            "loaded job home failure");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"ready_seq\":null,\"reason\":\"homing_failed\"") != NULL,
            "failed home blocks readiness");
    start_guarded(device, 93, "boot-test", "boot-test-job-1", "1");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "homing_failed") != NULL, "failed home rejects start");

    char ready_seq[21];
    char stale_seq[21];
    home_loaded_job(device, 94, 1800, output, sizeof(output), stale_seq);
    feed(device, 95, "device.jog.start",
         "{\"axis\":\"x\",\"direction\":\"+\",\"feedrate\":600}");
    (void)drain(device, output, sizeof(output));
    start_guarded(device, 96, "boot-test", "boot-test-job-1", stale_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "jog_active") != NULL, "active jog rejects start");
    feed(device, 97, "device.jog.stop", "{\"axis\":\"x\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "home_required") != NULL,
            "stopping jog does not restore invalidated readiness");
    home_loaded_job(device, 98, 2300, output, sizeof(output), ready_seq);
    require(strcmp(ready_seq, stale_seq) != 0, "rehome issues a fresh sequence");
    start_guarded(device, 99, "boot-test", "boot-test-job-1", stale_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "start_readiness_stale") != NULL,
            "a stale readiness sequence cannot start the same job");
    start_guarded(device, 100, "prior-boot", "boot-test-job-1", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "start_target_mismatch") != NULL,
            "start rejects a prior runtime");
    start_guarded(device, 101, "boot-test", "wrong-job", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "start_target_mismatch") != NULL,
            "start rejects a different job");
    start_guarded(device, 6, "boot-test", "boot-test-job-1", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"running\"") != NULL,
            "running phase");
    require(strstr(output, "\"accepted\":\"start\","
                           "\"job_id\":\"boot-test-job-1\"") != NULL,
            "guarded start echoes current job id");
    start_guarded(device, 102, "boot-test", "boot-test-job-1", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "job_not_loaded") != NULL &&
                strstr(output, "device.job.started") == NULL,
            "consumed readiness cannot start twice");
    feed(device, 37, "device.device.home", "{}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "home rejects running job motion");
    require(iot_device_tick(device, 2400, &error), "processing tick");
    (void)drain(device, output, sizeof(output));
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"phase\":\"finished\"") != NULL,
            "processing reaches finished");
    require(strstr(output, "device.job.finished") != NULL,
            "finished lifecycle event");

    feed(device, 7, "device.job.download",
         "{\"file_url\":\"http://127.0.0.1/unsupported.gcode\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "second download action");
    require(iot_device_download_complete(device, "boot-test-job-2", &error),
            "second download complete");
    (void)drain(device, output, sizeof(output));
    feed(device, 8, "device.job.load",
         "{\"job_id\":\"boot-test-job-2\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "second load action");
    require(iot_device_load_gcode(device, "boot-test-job-2",
                                  (const uint8_t *)"G91\nG1 X1 F100\n",
                                  strlen("G91\nG1 X1 F100\n"), &error),
            "unsupported dialect transitions to failed");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"failed\"") != NULL,
            "unsupported mode fails explicitly");
    require(strstr(output, "unsupported G code") != NULL,
            "unsupported mode has reason");

    feed(device, 9, "device.job.download",
         "{\"file_url\":\"http://127.0.0.1/sample-raster.gcode\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "maker sample download action");
    require(iot_device_download_complete(device, "boot-test-job-3", &error),
            "maker sample download complete");
    (void)drain(device, output, sizeof(output));
    feed(device, 10, "device.job.load",
         "{\"job_id\":\"boot-test-job-3\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "maker sample load action");
    require(iot_device_load_gcode(device, "boot-test-job-3", maker_sample,
                                  maker_sample_length, &error),
            "real maker-desktop sample load");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loaded\"") != NULL,
            "real maker-desktop sample reaches loaded");

    home_loaded_job(device, 103, 2900, output, sizeof(output), ready_seq);
    start_guarded(device, 38, "boot-test", "boot-test-job-1", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "sample start rejects stale job id");
    start_guarded(device, 39, "boot-test", "boot-test-job-3", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"running\"") != NULL,
            "sample starts with current job id");
    feed(device, 40, "device.job.cancel", "{\"job_id\":\"wrong-job\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"err\"") != NULL,
            "cancel rejects stale job id");
    feed(device, 41, "device.job.cancel",
         "{\"job_id\":\"boot-test-job-3\"}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"cancelled\"") != NULL,
            "cancel accepts the current job id");
    require(strstr(output, "\"accepted\":\"cancel\","
                           "\"job_id\":\"boot-test-job-3\"") != NULL,
            "guarded cancel echoes current job id");

    feed(device, 42, "device.job.download",
         "{\"file_url\":\"http://127.0.0.1/surface-engraving.gcode\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "surface engraving download action");
    require(iot_device_download_complete(device, "boot-test-job-4", &error),
            "surface engraving download complete");
    (void)drain(device, output, sizeof(output));
    feed(device, 43, "device.job.load",
         "{\"job_id\":\"boot-test-job-4\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "surface engraving load action");
    require(iot_device_load_gcode(device, "boot-test-job-4",
                                  surface_engraving_gcode,
                                  sizeof(surface_engraving_gcode) - 1, &error),
            "surface engraving JobArtifact load");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loaded\"") != NULL,
            "surface engraving reaches loaded");
    home_loaded_job(device, 104, 3400, output, sizeof(output), ready_seq);
    start_guarded(device, 44, "boot-test", "boot-test-job-4", ready_seq);
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"running\"") != NULL,
            "surface engraving starts through guarded job contract");
    require(iot_device_tick(device, 5000, &error),
            "surface engraving processing tick");
    (void)drain(device, output, sizeof(output));
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"phase\":\"finished\"") != NULL,
            "surface engraving reaches authoritative finished state");

    free(maker_sample);
    iot_device_free(device);
    puts("virtual-runtime: 1 scenario, 0 failed");
    return 0;
}
