#ifndef IOT_RUNTIME_INTERNAL_H
#define IOT_RUNTIME_INTERNAL_H

#include "iot_device.h"
#include "iot_frame.h"
#include "iot_gcode.h"

#define IOT_TX_CAPACITY 64U
#define IOT_TX_FRAME_CAPACITY 4096U
#define IOT_HOST_ACTION_CAPACITY 8U
#define IOT_OBSERVER_CAPACITY 8U
#define IOT_OBSERVER_IDLE_LEASE_MS 300000U

typedef enum job_phase {
    JOB_EMPTY,
    JOB_DOWNLOADING,
    JOB_DOWNLOADED,
    JOB_LOADING,
    JOB_LOADED,
    JOB_RUNNING,
    JOB_FINISHED,
    JOB_FAILED,
    JOB_CANCELLED
} job_phase;

typedef enum camera_phase {
    CAMERA_IDLE,
    CAMERA_CAPTURING,
    CAMERA_UPLOADING,
    CAMERA_READY,
    CAMERA_FAILED,
    CAMERA_CANCELLED
} camera_phase;

typedef enum homing_phase {
    HOMING_UNKNOWN,
    HOMING_ACTIVE,
    HOMING_HOMED,
    HOMING_FAILED
} homing_phase;

typedef struct tx_item {
    uint8_t data[IOT_TX_FRAME_CAPACITY];
    size_t len;
} tx_item;

typedef struct observer {
    char role[32];
    char id[129];
    uint64_t renewed_at_ms;
} observer;

struct iot_device {
    char device_id[129];
    char camera_id[129];
    char runtime_id[32];
    char camera_runtime_id[64];
    double time_scale;
    uint64_t device_seq;
    uint64_t job_counter;
    uint64_t camera_seq;
    uint64_t capture_counter;
    uint64_t last_tick_ms;
    uint64_t last_emit_ms;
    bool has_tick;

    camera_phase camera_phase;
    uint64_t camera_request_id;
    bool camera_has_request;
    char capture_id[64];
    char image_id[256];
    char workspace_id[64];
    char placement_revision[64];
    char captured_at[64];
    char camera_reason_code[64];
    char camera_reason_message[256];
    bool camera_reason_retryable;

    job_phase phase;
    char job_id[64];
    uint64_t ready_seq;
    bool homing_loaded_job;
    char failure_reason[256];
    uint64_t bytes_received;
    uint64_t bytes_total;
    bool total_known;
    unsigned percent;

    double x;
    double y;
    double z;
    homing_phase homing_phase;
    uint64_t homing_elapsed_ms;
    char homing_reason[256];
    bool jog_active;
    char jog_axis;
    double jog_direction;
    double jog_feedrate;

    iot_motion_plan plan;
    size_t segment_index;
    double segment_elapsed_ms;
    double processed_ms;

    observer observers[IOT_OBSERVER_CAPACITY];
    size_t observer_count;
    uint64_t observer_idle_ms;
    observer camera_observers[IOT_OBSERVER_CAPACITY];
    size_t camera_observer_count;
    uint64_t camera_observer_idle_ms;
    tx_item tx[IOT_TX_CAPACITY];
    size_t tx_head;
    size_t tx_count;
    iot_device_host_action actions[IOT_HOST_ACTION_CAPACITY];
    size_t action_head;
    size_t action_count;
};

void iot_set_error(iot_device_error *error, iot_device_status code,
                   const char *message);
bool iot_json_escape(const char *input, char *out, size_t capacity);
bool iot_queue_response(iot_device *device, const iot_frame *request,
                        const char *result_json);
bool iot_queue_error(iot_device *device, const iot_frame *request,
                     const char *message);
bool iot_queue_camera_response(iot_device *device, const iot_frame *request,
                               const char *result_json);
bool iot_queue_camera_error(iot_device *device, const iot_frame *request,
                            const char *message);
void iot_expire_observers(iot_device *device, uint64_t elapsed_ms);
bool iot_add_observer(iot_device *device, const iot_frame *request);
bool iot_add_camera_observer(iot_device *device, const iot_frame *request);
const char *iot_job_start_block(const iot_device *device);
bool iot_emit_to(iot_device *device, const observer *target, bool job,
                 bool position);
bool iot_commit(iot_device *device, bool job, bool position);
bool iot_emit_lifecycle(iot_device *device, const char *method,
                        const char *params);
bool iot_emit_camera_to(iot_device *device, const observer *target);
bool iot_camera_commit(iot_device *device);
bool iot_emit_camera_captured(iot_device *device);

#endif
