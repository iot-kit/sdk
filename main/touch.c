#include "touch.h"

#include <stddef.h>
#include <string.h>

#include "driver/gpio.h"
#include "driver/spi_master.h"
#include "esp_attr.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "display.h"
#include "sdkconfig.h"

#define XPT2046_CMD_X 0xd0
#define XPT2046_CMD_Y 0x90
#define XPT2046_CMD_Z1 0xb0
#define XPT2046_CMD_Z2 0xc0
#define XPT2046_SAMPLE_COUNT 5
#define XPT2046_ACTIVE_SAMPLE_MS 20
#define XPT2046_FALLBACK_SAMPLE_MS 200
#define XPT2046_DEBOUNCE_MS 40
#define XPT2046_DIAG_CLOCK_HZ 500000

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
static uint8_t s_last_x_rx[3];
static uint8_t s_last_y_rx[3];
static uint8_t s_last_z1_rx[3];
static uint8_t s_last_z2_rx[3];
static uint64_t s_last_sample_us;
static bool s_debounce_candidate;
static bool s_debounce_candidate_active;
static uint64_t s_debounce_started_us;
static volatile bool s_irq_pending;

static esp_err_t xpt2046_read_on(spi_device_handle_t device, uint8_t command,
                                 uint16_t *value, uint8_t rx_buf[3])
{
    uint8_t tx_buf[3] = {command, 0, 0};
    uint8_t local_rx_buf[3] = {0};
    spi_transaction_t transaction = {
        .length = 24,
        .tx_buffer = tx_buf,
        .rx_buffer = local_rx_buf,
    };

    esp_err_t err = spi_device_transmit(device, &transaction);
    if (err != ESP_OK) {
        return err;
    }

    memcpy(rx_buf, local_rx_buf, sizeof(local_rx_buf));
    const uint16_t raw =
        (uint16_t)(((uint16_t)local_rx_buf[1] << 8) | local_rx_buf[2]);
    *value = (uint16_t)((raw >> 3) & 0x0fff);
    return ESP_OK;
}

static esp_err_t xpt2046_read_channel(uint8_t command, uint16_t *value,
                                      uint8_t rx_buf[3])
{
    return xpt2046_read_on(s_touch_spi, command, value, rx_buf);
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

static void log_rx_frame(uint32_t clock_hz, const char *channel,
                         uint8_t command, uint16_t value,
                         const uint8_t rx_buf[3])
{
    ESP_LOGI(TAG,
             "sanity spi=%u mode=0 %s cmd=0x%02x rx=%02x %02x %02x value=%u",
             (unsigned)clock_hz, channel, command, rx_buf[0], rx_buf[1],
             rx_buf[2], value);
}

static void log_spi_sanity(spi_device_handle_t device, uint32_t clock_hz)
{
    static const struct {
        const char *name;
        uint8_t command;
    } channels[] = {
        {"x", XPT2046_CMD_X},
        {"y", XPT2046_CMD_Y},
        {"z1", XPT2046_CMD_Z1},
        {"z2", XPT2046_CMD_Z2},
    };

    for (size_t i = 0; i < sizeof(channels) / sizeof(channels[0]); ++i) {
        uint16_t value = 0;
        uint8_t rx_buf[3] = {0};
        const esp_err_t err = xpt2046_read_on(
            device, channels[i].command, &value, rx_buf);
        if (err == ESP_OK) {
            log_rx_frame(clock_hz, channels[i].name, channels[i].command,
                         value, rx_buf);
        } else {
            ESP_LOGE(TAG, "sanity spi=%u %s cmd=0x%02x failed: %s",
                     (unsigned)clock_hz, channels[i].name, channels[i].command,
                     esp_err_to_name(err));
        }
    }
}

static void IRAM_ATTR touch_irq_isr(void *arg)
{
    (void)arg;
    s_irq_pending = true;
}

static bool read_position(touch_state_t *state)
{
    uint16_t z1 = 0;
    uint16_t z2 = 0;
    esp_err_t err =
        xpt2046_read_channel(XPT2046_CMD_Z1, &z1, state->z1_rx);
    if (err == ESP_OK) {
        err = xpt2046_read_channel(XPT2046_CMD_Z2, &z2, state->z2_rx);
    }
    if (err != ESP_OK) {
        ESP_LOGW(TAG, "SPI read failed: %s", esp_err_to_name(err));
        return false;
    }

    uint32_t sum_x = 0;
    uint32_t sum_y = 0;

    for (int i = 0; i < XPT2046_SAMPLE_COUNT; ++i) {
        uint16_t raw_x = 0;
        uint16_t raw_y = 0;
        err = xpt2046_read_channel(XPT2046_CMD_X, &raw_x, state->x_rx);
        if (err == ESP_OK) {
            err = xpt2046_read_channel(XPT2046_CMD_Y, &raw_y, state->y_rx);
        }
        if (err != ESP_OK) {
            ESP_LOGW(TAG, "SPI sample failed: %s", esp_err_to_name(err));
            return false;
        }
        sum_x += raw_x;
        sum_y += raw_y;
    }

    state->z1 = z1;
    state->z2 = z2;
    state->raw_x = (uint16_t)(sum_x / XPT2046_SAMPLE_COUNT);
    state->raw_y = (uint16_t)(sum_y / XPT2046_SAMPLE_COUNT);
    if (z1 < CONFIG_IOTKIT_TOUCH_MIN_Z1 || !raw_in_range(state->raw_x) ||
        !raw_in_range(state->raw_y)) {
        return false;
    }

    int16_t normalized_x = normalized_coordinate(state->raw_x);
    int16_t normalized_y = normalized_coordinate(state->raw_y);

    if (IOTKIT_TOUCH_SWAP_XY_ENABLED) {
        const int16_t swapped = normalized_x;
        normalized_x = normalized_y;
        normalized_y = swapped;
    }

    state->x = scale_coordinate(normalized_x, IOTKIT_LCD_WIDTH,
                                IOTKIT_TOUCH_INVERT_X_ENABLED);
    state->y = scale_coordinate(normalized_y, IOTKIT_LCD_HEIGHT,
                                IOTKIT_TOUCH_INVERT_Y_ENABLED);
    return true;
}

static esp_err_t add_touch_device(uint32_t clock_hz,
                                  spi_device_handle_t *device)
{
    const spi_device_interface_config_t device_config = {
        .clock_speed_hz = (int)clock_hz,
        .mode = 0,
        .spics_io_num = CONFIG_IOTKIT_TOUCH_CS,
        .queue_size = 3,
    };
    return spi_bus_add_device(SPI2_HOST, &device_config, device);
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

    err = gpio_install_isr_service(0);
    if (err != ESP_OK && err != ESP_ERR_INVALID_STATE) {
        return err;
    }
    err = gpio_isr_handler_add(CONFIG_IOTKIT_TOUCH_IRQ, touch_irq_isr, NULL);
    if (err != ESP_OK) {
        return err;
    }
    err = gpio_set_intr_type(CONFIG_IOTKIT_TOUCH_IRQ, GPIO_INTR_ANYEDGE);
    if (err != ESP_OK) {
        return err;
    }

    err = add_touch_device(CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ, &s_touch_spi);
    if (err != ESP_OK) {
        return err;
    }

    ESP_LOGI(TAG, "XPT2046 ready: CS=%d IRQ=%d SPI=%d Hz raw_range=%d..%d",
             CONFIG_IOTKIT_TOUCH_CS, CONFIG_IOTKIT_TOUCH_IRQ,
             CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ,
             CONFIG_IOTKIT_TOUCH_RAW_MIN, CONFIG_IOTKIT_TOUCH_RAW_MAX);

    log_spi_sanity(s_touch_spi, CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ);
    if (CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ != XPT2046_DIAG_CLOCK_HZ) {
        spi_device_handle_t alternate = NULL;
        err = spi_bus_remove_device(s_touch_spi);
        s_touch_spi = NULL;
        if (err == ESP_OK) {
            err = add_touch_device(XPT2046_DIAG_CLOCK_HZ, &alternate);
        }
        if (err == ESP_OK) {
            log_spi_sanity(alternate, XPT2046_DIAG_CLOCK_HZ);
            err = spi_bus_remove_device(alternate);
        }

        spi_device_handle_t restored = NULL;
        const esp_err_t restore_err =
            add_touch_device(CONFIG_IOTKIT_TOUCH_SPI_CLOCK_HZ, &restored);
        s_touch_spi = restored;
        if (err == ESP_OK) {
            err = restore_err;
        }
        if (err != ESP_OK) {
            ESP_LOGE(TAG, "sanity clock switch failed: %s",
                     esp_err_to_name(err));
            return err;
        }
    }

    ESP_LOGI(TAG, "TOUCH DIAG ready: press and release any corner");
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

    const uint64_t now_us = (uint64_t)esp_timer_get_time();
    const bool irq_active =
        gpio_get_level(CONFIG_IOTKIT_TOUCH_IRQ) == 0;
    const uint32_t sample_interval_ms =
        (irq_active || s_debounce_candidate_active)
            ? XPT2046_ACTIVE_SAMPLE_MS
            : XPT2046_FALLBACK_SAMPLE_MS;

    touch_state_t current = {
        .pressed = s_last_pressed,
        .x = s_last_x,
        .y = s_last_y,
        .raw_x = s_last_raw_x,
        .raw_y = s_last_raw_y,
        .z1 = s_last_z1,
        .z2 = s_last_z2,
        .irq_level = gpio_get_level(CONFIG_IOTKIT_TOUCH_IRQ),
    };
    memcpy(current.x_rx, s_last_x_rx, sizeof(current.x_rx));
    memcpy(current.y_rx, s_last_y_rx, sizeof(current.y_rx));
    memcpy(current.z1_rx, s_last_z1_rx, sizeof(current.z1_rx));
    memcpy(current.z2_rx, s_last_z2_rx, sizeof(current.z2_rx));

    if (s_irq_pending || s_last_sample_us == 0 ||
        now_us - s_last_sample_us >=
            (uint64_t)sample_interval_ms * 1000ULL) {
        s_irq_pending = false;
        const bool sample_pressed = read_position(&current);
        current.irq_level = gpio_get_level(CONFIG_IOTKIT_TOUCH_IRQ);
        s_last_sample_us = now_us;

        if (sample_pressed) {
            s_last_x = current.x;
            s_last_y = current.y;
        }
        s_last_raw_x = current.raw_x;
        s_last_raw_y = current.raw_y;
        s_last_z1 = current.z1;
        s_last_z2 = current.z2;
        memcpy(s_last_x_rx, current.x_rx, sizeof(s_last_x_rx));
        memcpy(s_last_y_rx, current.y_rx, sizeof(s_last_y_rx));
        memcpy(s_last_z1_rx, current.z1_rx, sizeof(s_last_z1_rx));
        memcpy(s_last_z2_rx, current.z2_rx, sizeof(s_last_z2_rx));

        if (sample_pressed == s_last_pressed) {
            s_debounce_candidate_active = false;
        } else {
            if (!s_debounce_candidate_active ||
                sample_pressed != s_debounce_candidate) {
                s_debounce_candidate = sample_pressed;
                s_debounce_candidate_active = true;
                s_debounce_started_us = now_us;
            } else if (now_us - s_debounce_started_us >=
                       (uint64_t)XPT2046_DEBOUNCE_MS * 1000ULL) {
                s_last_pressed = sample_pressed;
                s_debounce_candidate_active = false;
                current.pressed = sample_pressed;
                current.just_pressed = sample_pressed;
                current.just_released = !sample_pressed;
            }
        }
    }

    if (current.just_pressed) {
#ifdef CONFIG_IOTKIT_TOUCH_DIAG_LOG_TRANSITIONS
        ESP_LOGI(TAG,
                 "TOUCH STATE pressed=1 raw_x=%u raw_y=%u z1=%u z2=%u "
                 "irq=%d mapped_x=%d mapped_y=%d",
                 current.raw_x, current.raw_y, current.z1, current.z2,
                 current.irq_level, current.x, current.y);
#endif
    } else if (current.just_released) {
#ifdef CONFIG_IOTKIT_TOUCH_DIAG_LOG_TRANSITIONS
        ESP_LOGI(TAG,
                 "TOUCH STATE pressed=0 raw_x=%u raw_y=%u z1=%u z2=%u "
                 "irq=%d mapped_x=%d mapped_y=%d last_raw_x=%u "
                 "last_raw_y=%u last_mapped_x=%d last_mapped_y=%d",
                 current.raw_x, current.raw_y, current.z1, current.z2,
                 current.irq_level, current.x, current.y, s_last_raw_x,
                 s_last_raw_y, s_last_x, s_last_y);
#endif
        current.x = s_last_x;
        current.y = s_last_y;
        current.raw_x = s_last_raw_x;
        current.raw_y = s_last_raw_y;
        current.z1 = s_last_z1;
        current.z2 = s_last_z2;
    }

    *state = current;
    return ESP_OK;
}
