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

static void feed(iot_device *device, uint64_t request_id, const char *method,
                 const char *params) {
    char frame[4096];
    iot_device_error error;
    int length = snprintf(
        frame, sizeof(frame),
        "{\"source\":{\"role\":\"client\",\"id\":\"isolated-app\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"isolated-device\"},"
        "\"kind\":\"req\",\"request_id\":%llu,"
        "\"payload\":{\"request_id\":%llu,\"method\":\"%s\","
        "\"params\":%s}}",
        (unsigned long long)request_id, (unsigned long long)request_id,
        method, params);
    require(length > 0 && (size_t)length < sizeof(frame), "request encode");
    if (!iot_device_feed_rx(device, (const uint8_t *)frame, (size_t)length,
                            &error)) {
        fprintf(stderr, "request %llu %s failed: %.*s\n",
                (unsigned long long)request_id, method,
                (int)error.message.len, error.message.data);
        require(0, "request feed");
    }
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
    iot_device_error error;
    iot_device_host_action action;
    uint8_t *maker_sample;
    size_t maker_sample_length;
    require(argc == 2, "maker sample path argument");
    maker_sample = read_file(argv[1], &maker_sample_length);
    iot_device *device = iot_device_new(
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
    feed(device, 3, "device.jog.stop", "{\"axis\":\"x\"}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_tick(device, 300, &error), "stopped tick");
    snapshot(device, state, sizeof(state));
    require(strstr(state, "\"x\":1.000000") != NULL,
            "jog stop freezes position");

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

    feed(device, 5, "device.job.load", "{}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loading\"") != NULL,
            "loading phase is explicit");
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

    feed(device, 6, "device.job.start", "{}");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"running\"") != NULL,
            "running phase");
    require(iot_device_tick(device, 400, &error), "processing tick");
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
    feed(device, 8, "device.job.load", "{}");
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
    feed(device, 10, "device.job.load", "{}");
    (void)drain(device, output, sizeof(output));
    require(iot_device_poll_host_action(device, &action, &error),
            "maker sample load action");
    require(iot_device_load_gcode(device, "boot-test-job-3", maker_sample,
                                  maker_sample_length, &error),
            "real maker-desktop sample load");
    (void)drain(device, output, sizeof(output));
    require(strstr(output, "\"phase\":\"loaded\"") != NULL,
            "real maker-desktop sample reaches loaded");

    free(maker_sample);
    iot_device_free(device);
    puts("virtual-runtime: 1 scenario, 0 failed");
    return 0;
}
