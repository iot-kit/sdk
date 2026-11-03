#include "../src/iot_frame.h"

#include <stdio.h>
#include <string.h>

static uint8_t input[IOT_FRAME_MAX_BYTES];
static uint8_t encoded[IOT_FRAME_MAX_BYTES];

static int path(char *out, size_t cap, const char *root, const char *group,
                const char *name) {
    int n = snprintf(out, cap, "%s/%s/%s", root, group, name);
    return n > 0 && (size_t)n < cap ? 0 : -1;
}

static void trim(char *line) {
    line[strcspn(line, "\r\n")] = '\0';
}

static int load(const char *file, uint8_t *out, size_t cap, size_t *len) {
    FILE *f = fopen(file, "rb");
    long size;
    if (f == NULL || fseek(f, 0, SEEK_END) != 0 ||
        (size = ftell(f)) < 0 || (size_t)size > cap ||
        fseek(f, 0, SEEK_SET) != 0) {
        if (f != NULL) {
            fclose(f);
        }
        return -1;
    }
    *len = (size_t)size;
    if (fread(out, 1, *len, f) != *len) {
        fclose(f);
        return -1;
    }
    fclose(f);
    if (*len > 0 && out[*len - 1] == '\n') {
        (*len)--;
    }
    if (*len > 0 && out[*len - 1] == '\r') {
        (*len)--;
    }
    return 0;
}

static int roundtrip(const char *root) {
    char indexPath[4096];
    char file[4096];
    char name[512];
    char line[512];
    FILE *index;
    size_t cases = 0;
    size_t failures = 0;
    if (path(indexPath, sizeof(indexPath), root, "frame-roundtrip",
             "index.tsv") != 0 ||
        (index = fopen(indexPath, "r")) == NULL) {
        perror("frame-roundtrip/index.tsv");
        return 1;
    }
    while (fgets(line, sizeof(line), index) != NULL) {
        iot_frame frame;
        size_t len;
        size_t wire;
        trim(line);
        if (line[0] == '\0') {
            continue;
        }
        snprintf(name, sizeof(name), "%s", line);
        cases++;
        if (path(file, sizeof(file), root, "frame-roundtrip", name) != 0 ||
            load(file, input, sizeof(input), &len) != 0 ||
            iot_frame_decode(input, len, &frame) != IOT_DEVICE_STATUS_OK ||
            (wire = iot_frame_encode(&frame, encoded, sizeof(encoded))) == 0 ||
            wire != len || memcmp(input, encoded, len) != 0) {
            fprintf(stderr, "FAIL roundtrip: %s\n", name);
            failures++;
        }
    }
    fclose(index);
    printf("frame-roundtrip: %zu cases, %zu failed\n", cases, failures);
    return failures == 0 ? 0 : 1;
}

static int oversized(const char *file) {
    FILE *f = fopen(file, "r");
    size_t bytes = 0;
    iot_frame frame;
    int ok;
    if (f == NULL || fscanf(f, "declared_bytes\t%zu", &bytes) != 1) {
        if (f != NULL) {
            fclose(f);
        }
        return 0;
    }
    fclose(f);
    ok = iot_frame_decode(input, bytes, &frame) ==
         IOT_DEVICE_STATUS_INVALID_FRAME;
    return ok && bytes > IOT_FRAME_MAX_BYTES;
}

static int ends_with(const char *text, const char *suffix) {
    size_t n = strlen(text);
    size_t m = strlen(suffix);
    return n >= m && memcmp(text + n - m, suffix, m) == 0;
}

static int invalid(const char *root) {
    char indexPath[4096];
    char file[4096];
    char name[512];
    char expected[64];
    char line[512];
    FILE *index;
    size_t cases = 0;
    size_t failures = 0;
    if (path(indexPath, sizeof(indexPath), root, "invalid-frames",
             "index.tsv") != 0 ||
        (index = fopen(indexPath, "r")) == NULL) {
        perror("invalid-frames/index.tsv");
        return 1;
    }
    while (fgets(line, sizeof(line), index) != NULL) {
        iot_frame frame;
        iot_device_status status;
        size_t len = 0;
        int ok;
        trim(line);
        if (line[0] == '\0') {
            continue;
        }
        cases++;
        if (sscanf(line, "%511s %63s", name, expected) != 2 ||
            path(file, sizeof(file), root, "invalid-frames", name) != 0) {
            fprintf(stderr, "FAIL invalid: malformed index line\n");
            failures++;
            continue;
        }
        if (ends_with(name, ".meta")) {
            ok = oversized(file);
            status = ok ? IOT_DEVICE_STATUS_OK :
                          IOT_DEVICE_STATUS_INVALID_FRAME;
        } else if (load(file, input, sizeof(input), &len) != 0) {
            ok = 0;
            status = IOT_DEVICE_STATUS_INVALID_FRAME;
        } else {
            status = iot_frame_decode(input, len, &frame);
            if (strcmp(expected, "method_not_found") == 0) {
                ok = status == IOT_DEVICE_STATUS_OK &&
                     !iot_frame_known_method(&frame);
            } else {
                ok = strcmp(expected, "invalid_frame") == 0 &&
                     status == IOT_DEVICE_STATUS_INVALID_FRAME;
            }
        }
        if (!ok || (!ends_with(name, ".meta") &&
                    strcmp(expected, "method_not_found") != 0 &&
                    status != IOT_DEVICE_STATUS_INVALID_FRAME)) {
            fprintf(stderr, "FAIL invalid: %s (%s)\n", name, expected);
            failures++;
        }
    }
    fclose(index);
    printf("invalid-frames: %zu cases, %zu failed\n", cases, failures);
    return failures == 0 ? 0 : 1;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s VECTOR_ROOT roundtrip|invalid\n", argv[0]);
        return 2;
    }
    if (strcmp(argv[2], "roundtrip") == 0) {
        return roundtrip(argv[1]);
    }
    if (strcmp(argv[2], "invalid") == 0) {
        return invalid(argv[1]);
    }
    fprintf(stderr, "unknown vector group: %s\n", argv[2]);
    return 2;
}
