#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "esp_err.h"

#define IOTKIT_TRANSPORT_EVENT_LEN 64

typedef enum {
    IOTKIT_LINK_NOT_CONFIGURED = 0,
    IOTKIT_LINK_STUB,
    IOTKIT_LINK_OFFLINE,
    IOTKIT_LINK_CONNECTING,
    IOTKIT_LINK_ONLINE,
    IOTKIT_LINK_ERROR,
} iotkit_link_state_t;

typedef struct {
    iotkit_link_state_t wifi;
    iotkit_link_state_t mqtt;
    bool ffi_attached;
    uint32_t touch_count;
    char last_event[IOTKIT_TRANSPORT_EVENT_LEN];
} transport_status_t;

void transport_init(void);
void transport_get_status(transport_status_t *status);
const char *transport_link_text(iotkit_link_state_t state);
void transport_note_touch_press(int16_t x, int16_t y);
void transport_note_touch_release(void);
void transport_set_event(const char *event);
void transport_tick(void);

/*
 * Reserved boundary for the future iot-sdk Rust C ABI. These functions are
 * intentionally unimplemented in M0 and must not be treated as protocol I/O.
 */
esp_err_t transport_feed_rx(const uint8_t *data, size_t length);
size_t transport_poll_tx(uint8_t *buffer, size_t capacity);
