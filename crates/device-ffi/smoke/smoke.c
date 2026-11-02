#include "iot_device.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void print_error(const char *operation, const iot_device_error *error) {
    fprintf(stderr,
            "%s failed: status=%d message=%.*s\n",
            operation,
            (int)error->code,
            (int)error->message.len,
            error->message.data != NULL ? (const char *)error->message.data : "");
}

static int bytes_contain(iot_device_bytes value, const char *needle) {
    if (value.data == NULL) {
        return 0;
    }
    char *copy = (char *)malloc(value.len + 1);
    if (copy == NULL) {
        return 0;
    }
    memcpy(copy, value.data, value.len);
    copy[value.len] = '\0';
    int found = strstr(copy, needle) != NULL;
    free(copy);
    return found;
}

int main(void) {
    static const char *config =
        "{\"device_id\":\"virtual-001\",\"target\":{\"role\":\"client\",\"id\":\"panel\"}}";
    static const char *request =
        "{\"source\":{\"role\":\"client\",\"id\":\"panel\"},"
        "\"target\":{\"role\":\"device\",\"id\":\"virtual-001\"},"
        "\"kind\":\"req\",\"request_id\":7,"
        "\"payload\":{\"request_id\":7,\"method\":\"device.jog.start\","
        "\"params\":{\"axis\":\"x\",\"direction\":\"+\",\"feedrate\":1200.0}}}";

    iot_device_error error = {0};
    iot_device *device = iot_device_new(config, &error);
    if (device == NULL) {
        print_error("iot_device_new", &error);
        iot_device_free_string(error.message);
        return 1;
    }

    if (!iot_device_feed_rx(device,
                            (const uint8_t *)request,
                            strlen(request),
                            &error)) {
        print_error("iot_device_feed_rx", &error);
        iot_device_free_string(error.message);
        iot_device_free(device);
        return 1;
    }

    if (!iot_device_tick(device, 10, &error)) {
        print_error("iot_device_tick", &error);
        iot_device_free_string(error.message);
        iot_device_free(device);
        return 1;
    }

    int saw_response = 0;
    int saw_position = 0;
    int saw_machine_state = 0;
    int tx_count = 0;

    for (;;) {
        iot_device_bytes frame = {0};
        if (!iot_device_poll_tx(device, &frame, &error)) {
            if (error.code != IOT_DEVICE_STATUS_OK) {
                print_error("iot_device_poll_tx", &error);
                iot_device_free_string(error.message);
                iot_device_free(device);
                return 1;
            }
            break;
        }

        printf("tx[%d] %.*s\n", tx_count, (int)frame.len, (const char *)frame.data);
        saw_response |= bytes_contain(frame, "\"kind\":\"resp\"");
        saw_position |= bytes_contain(frame, "\"method\":\"device.jog.position\"");
        saw_machine_state |=
            bytes_contain(frame, "\"method\":\"device.device.machine_state\"");
        tx_count++;
        iot_device_free_string(frame);
    }

    iot_device_free(device);

    if (tx_count != 3 || !saw_response || !saw_position || !saw_machine_state) {
        fprintf(stderr,
                "unexpected output: tx_count=%d response=%d position=%d machine_state=%d\n",
                tx_count,
                saw_response,
                saw_position,
                saw_machine_state);
        return 1;
    }

    printf("host C smoke passed: tx_count=%d\n", tx_count);
    return 0;
}
