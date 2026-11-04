#ifndef IOT_DEVICE_H
#define IOT_DEVICE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef IOT_DEVICE_ARENA_BYTES
#define IOT_DEVICE_ARENA_BYTES (256U * 1024U)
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

typedef enum iot_device_host_action_kind {
    IOT_DEVICE_HOST_ACTION_NONE = 0,
    IOT_DEVICE_HOST_ACTION_DOWNLOAD = 1,
    IOT_DEVICE_HOST_ACTION_LOAD_GCODE = 2
} iot_device_host_action_kind;

typedef struct iot_device_host_action {
    iot_device_host_action_kind kind;
    char job_id[64];
    char value[2048];
} iot_device_host_action;

iot_device *iot_device_new(const char *config_json, iot_device_error *out_error);
void iot_device_free(iot_device *device);
bool iot_device_feed_rx(iot_device *device, const uint8_t *frame_json,
                        size_t frame_len, iot_device_error *out_error);
bool iot_device_poll_tx(iot_device *device, iot_device_bytes *out_frame,
                        iot_device_error *out_error);
bool iot_device_tick(iot_device *device, uint64_t now_ms,
                     iot_device_error *out_error);
bool iot_device_poll_host_action(iot_device *device,
                                 iot_device_host_action *out_action,
                                 iot_device_error *out_error);
bool iot_device_download_progress(iot_device *device, const char *job_id,
                                  uint64_t bytes_received,
                                  bool total_known, uint64_t bytes_total,
                                  iot_device_error *out_error);
bool iot_device_download_complete(iot_device *device, const char *job_id,
                                  iot_device_error *out_error);
bool iot_device_download_failed(iot_device *device, const char *job_id,
                                const char *reason,
                                iot_device_error *out_error);
bool iot_device_load_gcode(iot_device *device, const char *job_id,
                           const uint8_t *gcode, size_t gcode_len,
                           iot_device_error *out_error);
bool iot_device_snapshot_json(iot_device *device, uint8_t *out,
                              size_t capacity, size_t *out_len,
                              iot_device_error *out_error);
void iot_device_free_string(iot_device_bytes value);

#ifdef __cplusplus
}
#endif

#endif
