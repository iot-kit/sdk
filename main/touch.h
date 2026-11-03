#pragma once

#include <stdbool.h>
#include <stdint.h>

#include "esp_err.h"

typedef struct {
    bool pressed;
    bool just_pressed;
    bool just_released;
    int16_t x;
    int16_t y;
    uint16_t raw_x;
    uint16_t raw_y;
    uint16_t z1;
    uint16_t z2;
    int irq_level;
    uint8_t x_rx[3];
    uint8_t y_rx[3];
    uint8_t z1_rx[3];
    uint8_t z2_rx[3];
} touch_state_t;

esp_err_t touch_init(void);
esp_err_t touch_poll(touch_state_t *state);
