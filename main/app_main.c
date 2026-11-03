#include <stdbool.h>

#include "board_info.h"
#include "display.h"
#include "esp_err.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "touch.h"
#include "transport.h"
#include "ui.h"

static const char *TAG = "app";

#define STATUS_REFRESH_MS 200

static void wait_after_fatal_error(void)
{
    while (true) {
        vTaskDelay(pdMS_TO_TICKS(1000));
    }
}

static esp_err_t present_status(const transport_status_t *transport,
                                const touch_state_t *touch)
{
    ui_render(transport, touch);
    return display_present();
}

void app_main(void)
{
    ESP_LOGI(TAG, "IoT Kit M0 hardware bring-up starting");

    board_info_t board_info;
    esp_err_t err = board_info_init(&board_info);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "board information failed: %s", esp_err_to_name(err));
        wait_after_fatal_error();
    }
    board_info_log(&board_info);

    err = display_init();
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "display initialization failed: %s", esp_err_to_name(err));
        wait_after_fatal_error();
    }

    const bool touch_ready = touch_init() == ESP_OK;
    if (!touch_ready) {
        ESP_LOGE(TAG, "touch initialization failed");
        transport_set_event("TOUCH INIT FAILED");
    }

    const bool transport_ready = transport_init() == ESP_OK;
    if (!transport_ready) {
        ESP_LOGE(TAG, "transport initialization failed");
        transport_set_event("TRANSPORT INIT FAILED");
    }

    err = ui_init(&board_info);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "UI initialization failed: %s", esp_err_to_name(err));
        wait_after_fatal_error();
    }

    touch_state_t touch = {0};
    transport_status_t transport;
    transport_get_status(&transport);

    err = present_status(&transport, &touch);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "initial display flush failed: %s", esp_err_to_name(err));
        wait_after_fatal_error();
    }
    display_backlight(true);
    ESP_LOGI(TAG, "status page visible; touch diagnostics are active");

    if (transport_ready) {
        err = transport_start_network();
        if (err != ESP_OK) {
            ESP_LOGE(TAG, "network worker start failed: %s",
                     esp_err_to_name(err));
        }
    }

    uint64_t next_display_us =
        (uint64_t)esp_timer_get_time() + STATUS_REFRESH_MS * 1000ULL;
    while (true) {
        bool refresh_now = false;
        if (touch_ready) {
            err = touch_poll(&touch);
            if (err != ESP_OK) {
                ESP_LOGW(TAG, "touch poll failed: %s", esp_err_to_name(err));
            } else if (touch.just_pressed || touch.just_released) {
                if (touch.just_pressed) {
                    transport_note_touch_press(touch.x, touch.y);
                } else {
                    transport_note_touch_release();
                }
                refresh_now = true;
            }
        }

        transport_tick();
        const uint64_t now_us = (uint64_t)esp_timer_get_time();
        if (refresh_now || now_us >= next_display_us) {
            next_display_us = now_us + STATUS_REFRESH_MS * 1000ULL;
            transport_get_status(&transport);
            err = present_status(&transport, &touch);
            if (err != ESP_OK) {
                ESP_LOGE(TAG, "display update failed: %s",
                         esp_err_to_name(err));
            }
        }
        vTaskDelay(pdMS_TO_TICKS(20));
    }
}
