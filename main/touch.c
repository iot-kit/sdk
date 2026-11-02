#include "touch.h"

#include <stddef.h>
#include <string.h>

#include "driver/gpio.h"
#include "driver/spi_master.h"
#include "esp_log.h"
#include "display.h"
#include "sdkconfig.h"

#define XPT2046_CMD_X 0xd0
#define XPT2046_CMD_Y 0x90
#define XPT2046_CMD_Z1 0xb0
#define XPT2046_CMD_Z2 0xc0
#define XPT2046_MIN_PRESSURE 20
#define XPT2046_SAMPLE_COUNT 5

#ifdef CONFIG_IOTKIT_TOUCH_SWAP_XY
#define IOTKIT_TOUCH_SWAP_XY_ENABLED true
#else
#define IOTKIT_TOUCH_SWAP_XY_ENABLED false
#endif

#ifdef CONFIG_IOTKIT_TOUCH_INVERT_X
#define IOTKIT_TOUCH_INVERT_X_ENABLED true
#else
#define IOTKIT_TOUCH_INVERT_X_ENABLED false
#endif

#ifdef CONFIG_IOTKIT_TOUCH_INVERT_Y
#define IOTKIT_TOUCH_INVERT_Y_ENABLED true
#else
#define IOTKIT_TOUCH_INVERT_Y_ENABLED false
#endif

static const char *TAG = "touch";
static spi_device_handle_t s_touch_spi;
static bool s_last_pressed;
static int16_t s_last_x;
static int16_t s_last_y;
static uint16_t s_last_raw_x;
static uint16_t s_last_raw_y;
static uint16_t s_last_z1;
static uint16_t s_last_z2;

static uint16_t xpt2046_read_channel(uint8_t command)
{
    uint8_t tx_buf[3] = {command, 0, 0};
    uint8_t rx_buf[3] = {0};
    spi_transaction_t transaction = {
        .length = 24,
        .tx_buffer = tx_buf,
        .rx_buffer = rx_buf,
    };

    esp_err_t err = spi_device_transmit(s_touch_spi, &transaction);
    if (err != ESP_OK) {
        return 0;
    }

    uint16_t raw = (uint16_t)(((uint16_t)rx_buf[1] << 8) | rx_buf[2]);
    return (uint16_t)((raw >> 3) & 0x0fff);
}

static bool raw_in_range(uint16_t value)
{
    return value > CONFIG_IOTKIT_TOUCH_RAW_MIN &&
           value < CONFIG_IOTKIT_TOUCH_RAW_MAX;
}

static int16_t normalized_coordinate(uint16_t raw)
{
    const int32_t min = CONFIG_IOTKIT_TOUCH_RAW_MIN;
    const int32_t max = CONFIG_IOTKIT_TOUCH_RAW_MAX;
    int32_t coordinate = ((int32_t)raw - min) * 1000 / (max - min);

    if (coordinate < 0) {
        coordinate = 0;
    } else if (coordinate > 1000) {
        coordinate = 1000;
    }
    return (int16_t)coordinate;
}

static int16_t scale_coordinate(int16_t normalized, int extent, bool invert)
{
    int32_t value = normalized;
    if (invert) {
        value = 1000 - value;
    }
    return (int16_t)(value * (extent - 1) / 1000);
}

static bool read_position(touch_state_t *state)
{
    const uint16_t z1 = xpt2046_read_channel(XPT2046_CMD_Z1);
    const uint16_t z2 = xpt2046_read_channel(XPT2046_CMD_Z2);
    uint32_t sum_x = 0;
    uint32_t sum_y = 0;
    uint16_t valid_samples = 0;

    for (int i = 0; i < XPT2046_SAMPLE_COUNT; ++i) {
        const uint16_t raw_x = xpt2046_read_channel(XPT2046_CMD_X);
        const uint16_t raw_y = xpt2046_read_channel(XPT2046_CMD_Y);
        if (raw_in_range(raw_x) && raw_in_range(raw_y)) {
            sum_x += raw_x;
            sum_y += raw_y;
            ++valid_samples;
        }
    }

    state->z1 = z1;
    state->z2 = z2;
    if (z1 < XPT2046_MIN_PRESSURE || valid_samples == 0) {
        return false;
    }

    const uint16_t raw_x = (uint16_t)(sum_x / valid_samples);
    const uint16_t raw_y = (uint16_t)(sum_y / valid_samples);
    int16_t normalized_x = normalized_coordinate(raw_x);
    int16_t normalized_y = normalized_coordinate(raw_y);

    if (IOTKIT_TOUCH_SWAP_XY_ENABLED) {
        const int16_t swapped = normalized_x;
        normalized_x = normalized_y;
        normalized_y = swapped;
    }

    state->raw_x = raw_x;
    state->raw_y = raw_y;
    state->x = scale_coordinate(normalized_x, IOTKIT_LCD_WIDTH,
                                IOTKIT_TOUCH_INVERT_X_ENABLED);
    state->y = scale_coordinate(normalized_y, IOTKIT_LCD_HEIGHT,
                                IOTKIT_TOUCH_INVERT_Y_ENABLED);
    return true;
}

esp_err_t touch_init(void)
{
    const gpio_config_t irq_config = {
        .pin_bit_mask = 1ULL << CONFIG_IOTKIT_TOUCH_IRQ,
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    esp_err_t err = gpio_config(&irq_config);
    if (err != ESP_OK) {
        return err;
    }

    const spi_device_interface_config_t device_config = {
        .clock_speed_hz = CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ,
        .mode = 0,
        .spics_io_num = CONFIG_IOTKIT_TOUCH_CS,
        .queue_size = 3,
    };
    err = spi_bus_add_device(SPI2_HOST, &device_config, &s_touch_spi);
    if (err != ESP_OK) {
        return err;
    }

    ESP_LOGI(TAG, "XPT2046 ready: CS=%d IRQ=%d SPI=%d Hz raw_range=%d..%d",
             CONFIG_IOTKIT_TOUCH_CS, CONFIG_IOTKIT_TOUCH_IRQ,
             CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ,
             CONFIG_IOTKIT_TOUCH_RAW_MIN, CONFIG_IOTKIT_TOUCH_RAW_MAX);
    return ESP_OK;
}

esp_err_t touch_poll(touch_state_t *state)
{
    if (state == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    if (s_touch_spi == NULL) {
        return ESP_ERR_INVALID_STATE;
    }

    touch_state_t current = {
        .x = s_last_x,
        .y = s_last_y,
        .raw_x = s_last_raw_x,
        .raw_y = s_last_raw_y,
        .z1 = s_last_z1,
        .z2 = s_last_z2,
        .irq_level = gpio_get_level(CONFIG_IOTKIT_TOUCH_IRQ),
    };

    if (current.irq_level == 0) {
        current.pressed = read_position(&current);
    }

    if (current.pressed) {
        s_last_x = current.x;
        s_last_y = current.y;
        s_last_raw_x = current.raw_x;
        s_last_raw_y = current.raw_y;
        s_last_z1 = current.z1;
        s_last_z2 = current.z2;
    }

    current.just_pressed = current.pressed && !s_last_pressed;
    current.just_released = !current.pressed && s_last_pressed;

    if (current.just_pressed) {
        ESP_LOGI(TAG,
                 "press raw_x=%u raw_y=%u z1=%u z2=%u mapped=%d,%d",
                 current.raw_x, current.raw_y, current.z1, current.z2,
                 current.x, current.y);
    } else if (current.just_released) {
        ESP_LOGI(TAG, "release last_raw_x=%u last_raw_y=%u last=%d,%d",
                 s_last_raw_x, s_last_raw_y, s_last_x, s_last_y);
        current.x = s_last_x;
        current.y = s_last_y;
        current.raw_x = s_last_raw_x;
        current.raw_y = s_last_raw_y;
        current.z1 = s_last_z1;
        current.z2 = s_last_z2;
    }

    s_last_pressed = current.pressed;
    *state = current;
    return ESP_OK;
}
