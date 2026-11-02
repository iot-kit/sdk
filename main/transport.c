#include "transport.h"

#include <stdio.h>
#include <string.h>

#include "esp_log.h"

static const char *TAG = "transport";
static transport_status_t s_status;

void transport_init(void)
{
    memset(&s_status, 0, sizeof(s_status));
    s_status.wifi = IOTKIT_LINK_NOT_CONFIGURED;
    s_status.mqtt = IOTKIT_LINK_STUB;
    s_status.ffi_attached = false;
    transport_set_event("READY FOR TOUCH");

    ESP_LOGI(TAG, "wifi=%s mqtt=%s ffi_attached=%d",
             transport_link_text(s_status.wifi),
             transport_link_text(s_status.mqtt),
             s_status.ffi_attached);
    ESP_LOGW(TAG, "network and protocol paths are status stubs in M0");
}

void transport_get_status(transport_status_t *status)
{
    if (status != NULL) {
        *status = s_status;
    }
}

const char *transport_link_text(iotkit_link_state_t state)
{
    switch (state) {
    case IOTKIT_LINK_NOT_CONFIGURED:
        return "NOT CONFIGURED";
    case IOTKIT_LINK_STUB:
        return "FFI STUB";
    case IOTKIT_LINK_OFFLINE:
        return "OFFLINE";
    case IOTKIT_LINK_CONNECTING:
        return "CONNECTING";
    case IOTKIT_LINK_ONLINE:
        return "ONLINE";
    case IOTKIT_LINK_ERROR:
        return "ERROR";
    default:
        return "UNKNOWN";
    }
}

void transport_note_touch_press(int16_t x, int16_t y)
{
    char event[IOTKIT_TRANSPORT_EVENT_LEN];
    ++s_status.touch_count;
    snprintf(event, sizeof(event), "TOUCH %lu PRESS %d,%d",
             (unsigned long)s_status.touch_count, x, y);
    transport_set_event(event);
}

void transport_note_touch_release(void)
{
    char event[IOTKIT_TRANSPORT_EVENT_LEN];
    snprintf(event, sizeof(event), "TOUCH %lu RELEASE",
             (unsigned long)s_status.touch_count);
    transport_set_event(event);
}

void transport_set_event(const char *event)
{
    if (event == NULL) {
        s_status.last_event[0] = '\0';
        return;
    }

    snprintf(s_status.last_event, sizeof(s_status.last_event), "%s", event);
}

void transport_tick(void)
{
    /* TODO: call the future iot-sdk transport tick through its C ABI. */
}

esp_err_t transport_feed_rx(const uint8_t *data, size_t length)
{
    (void)data;
    (void)length;
    /* TODO: forward bytes to the future iot-sdk Rust C ABI feed_rx entry. */
    return ESP_ERR_NOT_SUPPORTED;
}

size_t transport_poll_tx(uint8_t *buffer, size_t capacity)
{
    (void)buffer;
    (void)capacity;
    /* TODO: pull bytes from the future iot-sdk Rust C ABI poll_tx entry. */
    return 0;
}
