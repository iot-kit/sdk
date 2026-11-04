#include "iot_gcode.h"

#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LINE_CAPACITY 512U

typedef struct parser_state {
    double x;
    double y;
    double z;
    double feedrate;
    int motion;
} parser_state;

static void fail(char *error, size_t capacity, const char *message,
                 size_t line_number) {
    if (error != NULL && capacity > 0) {
        (void)snprintf(error, capacity, "line %zu: %s", line_number, message);
    }
}

static void strip_comments(char *line) {
    bool in_parentheses = false;
    char *read = line;
    char *write = line;
    while (*read != '\0') {
        if (!in_parentheses && *read == ';') {
            break;
        }
        if (*read == '(') {
            in_parentheses = true;
        } else if (*read == ')') {
            in_parentheses = false;
        } else if (!in_parentheses) {
            *write++ = *read;
        }
        read++;
    }
    *write = '\0';
}

static bool append_segment(iot_motion_plan *plan, const parser_state *before,
                           const parser_state *after, size_t line_number,
                           char *error, size_t error_capacity) {
    double dx = after->x - before->x;
    double dy = after->y - before->y;
    double dz = after->z - before->z;
    double distance = sqrt(dx * dx + dy * dy + dz * dz);
    double milliseconds;
    iot_motion_segment *segment;
    if (distance == 0.0) {
        return true;
    }
    if (plan->count >= IOT_GCODE_MAX_SEGMENTS) {
        fail(error, error_capacity, "motion plan exceeds segment limit",
             line_number);
        return false;
    }
    if (!(after->feedrate > 0.0) || !isfinite(after->feedrate)) {
        fail(error, error_capacity, "motion requires a positive feedrate",
             line_number);
        return false;
    }
    milliseconds = distance * 60000.0 / after->feedrate;
    if (!isfinite(milliseconds) || milliseconds > (double)UINT64_MAX) {
        fail(error, error_capacity, "motion duration is out of range",
             line_number);
        return false;
    }
    segment = &plan->segments[plan->count++];
    segment->start_x = before->x;
    segment->start_y = before->y;
    segment->start_z = before->z;
    segment->end_x = after->x;
    segment->end_y = after->y;
    segment->end_z = after->z;
    segment->duration_ms = (uint64_t)(milliseconds < 1.0 ? 1.0 : milliseconds);
    if (UINT64_MAX - plan->duration_ms < segment->duration_ms) {
        fail(error, error_capacity, "total motion duration overflow",
             line_number);
        return false;
    }
    plan->duration_ms += segment->duration_ms;
    return true;
}

static bool parse_line(char *line, size_t line_number, parser_state *state,
                       iot_motion_plan *plan, char *error,
                       size_t error_capacity) {
    parser_state next = *state;
    char *cursor = line;
    bool coordinates = false;
    bool set_origin = false;
    strip_comments(line);
    while (*cursor != '\0') {
        char letter;
        char *end;
        double value;
        while (isspace((unsigned char)*cursor)) {
            cursor++;
        }
        if (*cursor == '\0') {
            break;
        }
        if (!isalpha((unsigned char)*cursor)) {
            fail(error, error_capacity, "expected a G-code word", line_number);
            return false;
        }
        letter = (char)toupper((unsigned char)*cursor++);
        value = strtod(cursor, &end);
        if (end == cursor || !isfinite(value)) {
            fail(error, error_capacity, "invalid numeric word", line_number);
            return false;
        }
        cursor = end;
        if (letter == 'G') {
            int code = (int)value;
            if ((double)code != value) {
                fail(error, error_capacity, "fractional G code is unsupported",
                     line_number);
                return false;
            }
            if (code == 0 || code == 1) {
                next.motion = code;
            } else if (code == 21 || code == 90) {
                continue;
            } else if (code == 92) {
                set_origin = true;
            } else {
                fail(error, error_capacity, "unsupported G code", line_number);
                return false;
            }
        } else if (letter == 'X') {
            next.x = value;
            coordinates = true;
        } else if (letter == 'Y') {
            next.y = value;
            coordinates = true;
        } else if (letter == 'Z') {
            next.z = value;
            coordinates = true;
        } else if (letter == 'F') {
            next.feedrate = value;
        } else if (letter == 'M') {
            int code = (int)value;
            if ((double)code != value ||
                (code != 3 && code != 4 && code != 5 && code != 8 &&
                 code != 9)) {
                fail(error, error_capacity, "unsupported M code", line_number);
                return false;
            }
        } else if (letter == 'N' || letter == 'S') {
            continue;
        } else {
            fail(error, error_capacity, "unsupported G-code word", line_number);
            return false;
        }
    }
    if (coordinates && !set_origin) {
        if (next.motion != 0 && next.motion != 1) {
            fail(error, error_capacity, "coordinates require G0 or G1",
                 line_number);
            return false;
        }
        if (!append_segment(plan, state, &next, line_number, error,
                            error_capacity)) {
            return false;
        }
    }
    *state = next;
    return true;
}

bool iot_gcode_parse(const uint8_t *gcode, size_t len, iot_motion_plan *out,
                     char *error, size_t error_capacity) {
    parser_state state = {0.0, 0.0, 0.0, 1200.0, -1};
    size_t offset = 0;
    size_t line_number = 0;
    if (gcode == NULL || out == NULL) {
        fail(error, error_capacity, "gcode and output are required", 0);
        return false;
    }
    memset(out, 0, sizeof(*out));
    while (offset < len) {
        char line[LINE_CAPACITY];
        size_t start = offset;
        size_t line_len;
        while (offset < len && gcode[offset] != '\n' && gcode[offset] != '\r') {
            offset++;
        }
        line_len = offset - start;
        while (offset < len && (gcode[offset] == '\n' || gcode[offset] == '\r')) {
            offset++;
        }
        line_number++;
        if (line_len >= sizeof(line)) {
            fail(error, error_capacity, "line exceeds 511 bytes", line_number);
            return false;
        }
        memcpy(line, gcode + start, line_len);
        line[line_len] = '\0';
        if (!parse_line(line, line_number, &state, out, error,
                        error_capacity)) {
            return false;
        }
    }
    if (out->count == 0) {
        fail(error, error_capacity, "no supported G0/G1 motion found", 0);
        return false;
    }
    return true;
}
