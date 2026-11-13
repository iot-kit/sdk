#ifndef IOT_FRAME_H
#define IOT_FRAME_H

#include "iot_device.h"

#define IOT_FRAME_MAX_BYTES (8U * 1024U * 1024U)

typedef enum iot_frame_kind {
    IOT_FRAME_REQ,
    IOT_FRAME_RESP,
    IOT_FRAME_EVENT
} iot_frame_kind;

typedef struct iot_frame {
    char source_role[32];
    char source_id[129];
    char target_role[32];
    char target_id[129];
    char trace_id[129];
    char method[128];
    iot_frame_kind kind;
    uint64_t request_id;
    const uint8_t *payload;
    size_t payload_len;
    bool has_request_id;
    bool has_trace_id;
    bool has_method;
} iot_frame;

iot_device_status iot_frame_decode(const uint8_t *json, size_t len,
                                   iot_frame *out);
size_t iot_frame_encode(const iot_frame *frame, uint8_t *out, size_t capacity);
bool iot_frame_known_method(const iot_frame *frame);
bool iot_json_root_string(const uint8_t *json, size_t len, const char *key,
                          char *out, size_t capacity);
bool iot_json_root_number(const uint8_t *json, size_t len, const char *key,
                          double *out);
bool iot_json_nested_string(const uint8_t *json, size_t len,
                            const char *object_key, const char *key,
                            char *out, size_t capacity);
bool iot_json_nested_optional_string(const uint8_t *json, size_t len,
                                     const char *object_key, const char *key,
                                     char *out, size_t capacity,
                                     bool *out_present);
bool iot_json_nested_empty_object(const uint8_t *json, size_t len,
                                  const char *object_key);
bool iot_json_nested_number(const uint8_t *json, size_t len,
                            const char *object_key, const char *key,
                            double *out);
bool iot_json_path3_string(const uint8_t *json, size_t len,
                           const char *key1, const char *key2,
                           const char *key3, char *out, size_t capacity);
bool iot_json_path4_string(const uint8_t *json, size_t len,
                           const char *key1, const char *key2,
                           const char *key3, const char *key4,
                           char *out, size_t capacity);
bool iot_json_path3_value(const uint8_t *json, size_t len,
                          const char *key1, const char *key2,
                          const char *key3, char *out, size_t capacity);

#endif
