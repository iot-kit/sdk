#include "display.h"

#include <stddef.h>
#include <string.h>

#include "driver/gpio.h"
#include "driver/spi_master.h"
#include "esp_heap_caps.h"
#include "esp_lcd_panel_commands.h"
#include "esp_lcd_panel_io.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "sdkconfig.h"

#ifdef CONFIG_IOTKIT_LCD_INVERT
#define IOTKIT_LCD_INVERT_ENABLED true
#else
#define IOTKIT_LCD_INVERT_ENABLED false
#endif

#ifdef CONFIG_IOTKIT_LCD_BL_ACTIVE_LOW
#define IOTKIT_LCD_BL_ACTIVE_LOW_ENABLED true
#else
#define IOTKIT_LCD_BL_ACTIVE_LOW_ENABLED false
#endif

static const char *TAG = "display";

static esp_lcd_panel_io_handle_t s_io;
static uint16_t *s_canvas;
static uint16_t s_rows_per_chunk = 16;
static uint16_t *s_dma_pixels;
static SemaphoreHandle_t s_flush_done;

static bool on_color_done(esp_lcd_panel_io_handle_t panel_io,
                          esp_lcd_panel_io_event_data_t *event_data,
                          void *user_ctx)
{
    (void)panel_io;
    (void)event_data;
    (void)user_ctx;
    BaseType_t higher_priority_task_woken = pdFALSE;
    xSemaphoreGiveFromISR(s_flush_done, &higher_priority_task_woken);
    return higher_priority_task_woken == pdTRUE;
}

static esp_err_t send_cmd(uint8_t cmd, const uint8_t *data, size_t data_len)
{
    return esp_lcd_panel_io_tx_param(s_io, cmd, data, data_len);
}

static esp_err_t lcd_init_sequence(void)
{
    static const uint8_t power_ctrl_1[] = {0x23};
    static const uint8_t power_ctrl_2[] = {0x10};
    static const uint8_t vcom_ctrl_1[] = {0x3e, 0x28};
    static const uint8_t vcom_ctrl_2[] = {0x86};
    static const uint8_t madctl[] = {0x48};
    static const uint8_t pixel_format[] = {0x55};
    static const uint8_t frame_rate[] = {0x00, 0x18};
    static const uint8_t display_function[] = {0x08, 0x82, 0x27};
    static const uint8_t gamma_disable[] = {0x00};
    static const uint8_t gamma_curve[] = {0x01};
    static const uint8_t positive_gamma[] = {
        0x0f, 0x31, 0x2b, 0x0c, 0x0e, 0x08, 0x4e,
        0xf1, 0x37, 0x07, 0x10, 0x03, 0x0e, 0x09, 0x00,
    };
    static const uint8_t negative_gamma[] = {
        0x00, 0x0e, 0x14, 0x03, 0x11, 0x07, 0x31,
        0xc1, 0x48, 0x08, 0x0f, 0x0c, 0x31, 0x36, 0x0f,
    };

    esp_err_t err = send_cmd(LCD_CMD_SWRESET, NULL, 0);
    if (err != ESP_OK) {
        return err;
    }
    vTaskDelay(pdMS_TO_TICKS(120));

    err = send_cmd(LCD_CMD_SLPOUT, NULL, 0);
    if (err != ESP_OK) {
        return err;
    }
    vTaskDelay(pdMS_TO_TICKS(120));

    err = send_cmd(0xc0, power_ctrl_1, sizeof(power_ctrl_1));
    if (err == ESP_OK) {
        err = send_cmd(0xc1, power_ctrl_2, sizeof(power_ctrl_2));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xc5, vcom_ctrl_1, sizeof(vcom_ctrl_1));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xc7, vcom_ctrl_2, sizeof(vcom_ctrl_2));
    }
    if (err == ESP_OK) {
        err = send_cmd(LCD_CMD_MADCTL, madctl, sizeof(madctl));
    }
    if (err == ESP_OK) {
        err = send_cmd(LCD_CMD_COLMOD, pixel_format, sizeof(pixel_format));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xb1, frame_rate, sizeof(frame_rate));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xb6, display_function, sizeof(display_function));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xf2, gamma_disable, sizeof(gamma_disable));
    }
    if (err == ESP_OK) {
        err = send_cmd(0x26, gamma_curve, sizeof(gamma_curve));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xe0, positive_gamma, sizeof(positive_gamma));
    }
    if (err == ESP_OK) {
        err = send_cmd(0xe1, negative_gamma, sizeof(negative_gamma));
    }
    if (err != ESP_OK) {
        return err;
    }

    err = send_cmd(IOTKIT_LCD_INVERT_ENABLED ? LCD_CMD_INVON : LCD_CMD_INVOFF,
                   NULL, 0);
    if (err == ESP_OK) {
        err = send_cmd(LCD_CMD_DISPON, NULL, 0);
    }
    return err;
}

esp_err_t display_init(void)
{
    ESP_LOGI(TAG, "ILI9341 %dx%d MOSI=%d MISO=%d SCLK=%d CS=%d DC=%d RST=%d BL=%d",
             IOTKIT_LCD_WIDTH, IOTKIT_LCD_HEIGHT,
             CONFIG_IOTKIT_LCD_MOSI, CONFIG_IOTKIT_LCD_MISO,
             CONFIG_IOTKIT_LCD_SCLK, CONFIG_IOTKIT_LCD_CS,
             CONFIG_IOTKIT_LCD_DC, CONFIG_IOTKIT_LCD_RST,
             CONFIG_IOTKIT_LCD_BL);

    const gpio_config_t bl_config = {
        .pin_bit_mask = 1ULL << CONFIG_IOTKIT_LCD_BL,
        .mode = GPIO_MODE_OUTPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    esp_err_t err = gpio_config(&bl_config);
    if (err != ESP_OK) {
        return err;
    }
    display_backlight(false);

    const spi_bus_config_t bus_config = {
        .mosi_io_num = CONFIG_IOTKIT_LCD_MOSI,
        .miso_io_num = CONFIG_IOTKIT_LCD_MISO,
        .sclk_io_num = CONFIG_IOTKIT_LCD_SCLK,
        .quadwp_io_num = -1,
        .quadhd_io_num = -1,
        .max_transfer_sz = IOTKIT_LCD_WIDTH * s_rows_per_chunk * sizeof(uint16_t),
    };
    err = spi_bus_initialize(SPI2_HOST, &bus_config, SPI_DMA_CH_AUTO);
    if (err != ESP_OK) {
        return err;
    }

    s_flush_done = xSemaphoreCreateBinary();
    if (s_flush_done == NULL) {
        return ESP_ERR_NO_MEM;
    }

    const esp_lcd_panel_io_spi_config_t io_config = {
        .cs_gpio_num = CONFIG_IOTKIT_LCD_CS,
        .dc_gpio_num = CONFIG_IOTKIT_LCD_DC,
        .spi_mode = 0,
        .pclk_hz = CONFIG_IOTKIT_LCD_PIXEL_CLOCK_HZ,
        .trans_queue_depth = 4,
        .lcd_cmd_bits = 8,
        .lcd_param_bits = 8,
    };
    err = esp_lcd_new_panel_io_spi(SPI2_HOST, &io_config, &s_io);
    if (err != ESP_OK) {
        return err;
    }

    const esp_lcd_panel_io_callbacks_t callbacks = {
        .on_color_trans_done = on_color_done,
    };
    err = esp_lcd_panel_io_register_event_callbacks(s_io, &callbacks, NULL);
    if (err != ESP_OK) {
        return err;
    }

    const gpio_config_t reset_config = {
        .pin_bit_mask = 1ULL << CONFIG_IOTKIT_LCD_RST,
        .mode = GPIO_MODE_OUTPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    err = gpio_config(&reset_config);
    if (err != ESP_OK) {
        return err;
    }
    gpio_set_level(CONFIG_IOTKIT_LCD_RST, 0);
    vTaskDelay(pdMS_TO_TICKS(20));
    gpio_set_level(CONFIG_IOTKIT_LCD_RST, 1);
    vTaskDelay(pdMS_TO_TICKS(120));

    err = lcd_init_sequence();
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "ILI9341 init sequence failed: %s", esp_err_to_name(err));
        return err;
    }

    const size_t canvas_bytes =
        IOTKIT_LCD_WIDTH * IOTKIT_LCD_HEIGHT * sizeof(uint16_t);
    s_canvas = heap_caps_malloc(canvas_bytes, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (s_canvas == NULL) {
        ESP_LOGW(TAG, "PSRAM canvas allocation failed, trying internal RAM");
        s_canvas = heap_caps_malloc(canvas_bytes, MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT);
    }
    if (s_canvas == NULL) {
        return ESP_ERR_NO_MEM;
    }

    const size_t chunk_bytes =
        IOTKIT_LCD_WIDTH * s_rows_per_chunk * sizeof(uint16_t);
    s_dma_pixels = heap_caps_malloc(chunk_bytes, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
    if (s_dma_pixels == NULL) {
        return ESP_ERR_NO_MEM;
    }

    ESP_LOGI(TAG, "ready: spi=%d Hz canvas=%u bytes chunk=%u bytes",
             CONFIG_IOTKIT_LCD_PIXEL_CLOCK_HZ,
             (unsigned)canvas_bytes, (unsigned)chunk_bytes);
    return ESP_OK;
}

uint16_t *display_canvas(void)
{
    return s_canvas;
}

static esp_err_t set_window(uint16_t y_start, uint16_t y_end)
{
    const uint8_t columns[] = {
        0,
        0,
        (uint8_t)((IOTKIT_LCD_WIDTH - 1) >> 8),
        (uint8_t)((IOTKIT_LCD_WIDTH - 1) & 0xff),
    };
    const uint8_t rows[] = {
        (uint8_t)(y_start >> 8),
        (uint8_t)(y_start & 0xff),
        (uint8_t)((y_end - 1) >> 8),
        (uint8_t)((y_end - 1) & 0xff),
    };

    esp_err_t err = send_cmd(LCD_CMD_CASET, columns, sizeof(columns));
    if (err != ESP_OK) {
        return err;
    }
    return send_cmd(LCD_CMD_RASET, rows, sizeof(rows));
}

esp_err_t display_present(void)
{
    if (s_io == NULL || s_canvas == NULL || s_dma_pixels == NULL) {
        return ESP_ERR_INVALID_STATE;
    }

    for (uint16_t y = 0; y < IOTKIT_LCD_HEIGHT; y += s_rows_per_chunk) {
        const uint16_t rows = (uint16_t)((y + s_rows_per_chunk <= IOTKIT_LCD_HEIGHT)
                                             ? s_rows_per_chunk
                                             : (IOTKIT_LCD_HEIGHT - y));
        const size_t pixel_count = (size_t)IOTKIT_LCD_WIDTH * rows;
        uint8_t *dst = (uint8_t *)s_dma_pixels;
        const uint16_t *src = s_canvas + (size_t)y * IOTKIT_LCD_WIDTH;

        for (size_t i = 0; i < pixel_count; ++i) {
            const uint16_t pixel = src[i];
            dst[i * 2] = (uint8_t)(pixel >> 8);
            dst[i * 2 + 1] = (uint8_t)(pixel & 0xff);
        }

        esp_err_t err = set_window(y, (uint16_t)(y + rows));
        if (err != ESP_OK) {
            return err;
        }

        xSemaphoreTake(s_flush_done, 0);
        err = esp_lcd_panel_io_tx_color(s_io, LCD_CMD_RAMWR, s_dma_pixels,
                                        pixel_count * sizeof(uint16_t));
        if (err != ESP_OK) {
            return err;
        }
        if (xSemaphoreTake(s_flush_done, pdMS_TO_TICKS(1000)) != pdTRUE) {
            ESP_LOGE(TAG, "timed out flushing rows %u..%u", y, y + rows);
            return ESP_ERR_TIMEOUT;
        }
    }

    return ESP_OK;
}

void display_backlight(bool enabled)
{
    const int active_level = IOTKIT_LCD_BL_ACTIVE_LOW_ENABLED ? 0 : 1;
    gpio_set_level(CONFIG_IOTKIT_LCD_BL, enabled ? active_level : !active_level);
}
