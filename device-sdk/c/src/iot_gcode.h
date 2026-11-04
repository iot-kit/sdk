#ifndef IOT_GCODE_H
#define IOT_GCODE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define IOT_GCODE_MAX_SEGMENTS 2048U

typedef struct iot_motion_segment {
    double start_x;
    double start_y;
    double start_z;
    double end_x;
    double end_y;
    double end_z;
    uint64_t duration_ms;
} iot_motion_segment;

typedef struct iot_motion_plan {
    iot_motion_segment segments[IOT_GCODE_MAX_SEGMENTS];
    size_t count;
    uint64_t duration_ms;
} iot_motion_plan;

bool iot_gcode_parse(const uint8_t *gcode, size_t len, iot_motion_plan *out,
                     char *error, size_t error_capacity);

#endif
