#ifndef IOT_DEVICE_H
#define IOT_DEVICE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum iot_device_status {
    IOT_DEVICE_STATUS_OK = 0,
    IOT_DEVICE_STATUS_INVALID_ARGUMENT = 1,
    IOT_DEVICE_STATUS_INVALID_CONFIG = 2,
    IOT_DEVICE_STATUS_INVALID_FRAME = 3,
    IOT_DEVICE_STATUS_QUEUE_FULL = 4,
    IOT_DEVICE_STATUS_SDK_ERROR = 5,
    IOT_DEVICE_STATUS_PANIC = 6
} iot_device_status;

typedef struct iot_device iot_device;

typedef struct iot_device_bytes {
    uint8_t *data;
    size_t len;
} iot_device_bytes;

typedef struct iot_device_error {
    iot_device_status code;
    iot_device_bytes message;
} iot_device_error;

/*
 * Create a virtual device.
 *
 * config_json is a UTF-8, null-terminated JSON object:
 *   {"device_id":"virtual-001","target":{"role":"client","id":"panel"}}
 *
 * out_error may be NULL. When it is not NULL, its previous message must have
 * been released before the same structure is reused.
 */
iot_device *iot_device_new(const char *config_json, iot_device_error *out_error);

/* Release a device created by iot_device_new. NULL is accepted. */
void iot_device_free(iot_device *device);

/*
 * Queue one complete Frame JSON received from the transport.
 *
 * The device does not own frame_json. Returns true when the frame was queued.
 * On false, inspect out_error when it is non-NULL.
 */
bool iot_device_feed_rx(iot_device *device,
                        const uint8_t *frame_json,
                        size_t frame_len,
                        iot_device_error *out_error);

/*
 * Remove at most one complete Frame JSON from the transmit queue.
 *
 * Returns true and initializes out_frame when a frame is available. Returns
 * false with IOT_DEVICE_STATUS_OK when the queue is empty. A non-OK status in
 * out_error means the call failed. The returned buffer must be released with
 * iot_device_free_string using the exact data and len values.
 */
bool iot_device_poll_tx(iot_device *device,
                        iot_device_bytes *out_frame,
                        iot_device_error *out_error);

/*
 * Advance reconnect state and process every currently queued inbound frame.
 * Responses and events produced by this call are collected by iot_device_poll_tx.
 */
bool iot_device_tick(iot_device *device,
                     uint64_t now_ms,
                     iot_device_error *out_error);

/*
 * Release a byte buffer returned by this header. Pass the exact data and len
 * values returned by the API. A zeroed value is accepted.
 */
void iot_device_free_string(iot_device_bytes value);

#ifdef __cplusplus
}
#endif

#endif
