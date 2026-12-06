#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "esp_err.h"

#define IOTKIT_TRANSPORT_EVENT_LEN 64
#define IOTKIT_TRANSPORT_IP_LEN 16
#define IOTKIT_TRANSPORT_DETAIL_LEN 80
#define IOTKIT_TRANSPORT_ERROR_LEN 80

typedef enum {
    IOTKIT_LINK_NOT_CONFIGURED = 0,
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
    uint32_t rx_frames;
    uint32_t tx_frames;
    char ip_address[IOTKIT_TRANSPORT_IP_LEN];
    char wifi_detail[IOTKIT_TRANSPORT_DETAIL_LEN];
    char mqtt_detail[IOTKIT_TRANSPORT_DETAIL_LEN];
    char last_command[IOTKIT_TRANSPORT_DETAIL_LEN];
    char last_response[IOTKIT_TRANSPORT_DETAIL_LEN];
    char last_error[IOTKIT_TRANSPORT_ERROR_LEN];
    char last_event[IOTKIT_TRANSPORT_EVENT_LEN];
} transport_status_t;

esp_err_t transport_init(void);
esp_err_t transport_start_network(void);
void transport_get_status(transport_status_t *status);
const char *transport_link_text(iotkit_link_state_t state);
void transport_note_touch_press(int16_t x, int16_t y);
void transport_note_touch_release(void);
void transport_set_event(const char *event);
void transport_tick(void);

/* Queue one complete Frame JSON received from MQTT. */
esp_err_t transport_feed_rx(const uint8_t *data, size_t length);
