#pragma once

#include <stdint.h>

#include "esp_err.h"

typedef struct {
    char chip_name[20];
    char device_id[32];
    uint32_t chip_revision;
    uint32_t core_count;
    uint32_t flash_bytes;
    uint32_t psram_bytes;
    uint8_t mac[6];
} board_info_t;

esp_err_t board_info_init(board_info_t *info);
void board_info_log(const board_info_t *info);
