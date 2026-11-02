#include "board_info.h"

#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "esp_chip_info.h"
#include "esp_flash.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_psram.h"
#include "sdkconfig.h"

static const char *TAG = "board";

static const char *chip_name(esp_chip_model_t model)
{
    switch (model) {
    case CHIP_ESP32:
        return "ESP32";
    case CHIP_ESP32S2:
        return "ESP32-S2";
    case CHIP_ESP32S3:
        return "ESP32-S3";
    case CHIP_ESP32C3:
        return "ESP32-C3";
    case CHIP_ESP32C2:
        return "ESP32-C2";
    case CHIP_ESP32C6:
        return "ESP32-C6";
    case CHIP_ESP32H2:
        return "ESP32-H2";
#ifdef CHIP_ESP32P4
    case CHIP_ESP32P4:
        return "ESP32-P4";
#endif
    default:
        return "UNKNOWN";
    }
}

esp_err_t board_info_init(board_info_t *info)
{
    if (info == NULL) {
        return ESP_ERR_INVALID_ARG;
    }

    memset(info, 0, sizeof(*info));

    esp_chip_info_t chip = {0};
    esp_chip_info(&chip);
    snprintf(info->chip_name, sizeof(info->chip_name), "%s",
             chip_name(chip.model));
    info->chip_revision = chip.revision;
    info->core_count = chip.cores;

    esp_err_t err = esp_read_mac(info->mac, ESP_MAC_WIFI_STA);
    if (err != ESP_OK) {
        return err;
    }

    snprintf(info->device_id, sizeof(info->device_id),
             "IOTKIT-%02X%02X%02X", info->mac[3], info->mac[4], info->mac[5]);

    uint32_t flash_bytes = 0;
    err = esp_flash_get_size(NULL, &flash_bytes);
    if (err != ESP_OK) {
        return err;
    }
    info->flash_bytes = flash_bytes;

    if (esp_psram_is_initialized()) {
        info->psram_bytes = (uint32_t)esp_psram_get_size();
    }

    return ESP_OK;
}

void board_info_log(const board_info_t *info)
{
    if (info == NULL) {
        return;
    }

    ESP_LOGI(TAG, "chip=%s rev=%" PRIu32 " cores=%" PRIu32,
             info->chip_name, info->chip_revision, info->core_count);
    ESP_LOGI(TAG, "mac=%02X:%02X:%02X:%02X:%02X:%02X device_id=%s",
             info->mac[0], info->mac[1], info->mac[2], info->mac[3],
             info->mac[4], info->mac[5], info->device_id);
    ESP_LOGI(TAG, "flash=%" PRIu32 " bytes psram=%" PRIu32 " bytes",
             info->flash_bytes, info->psram_bytes);
    ESP_LOGI(TAG, "psram_initialized=%d free_psram=%u bytes",
             esp_psram_is_initialized(),
             (unsigned)heap_caps_get_free_size(MALLOC_CAP_SPIRAM));
}
