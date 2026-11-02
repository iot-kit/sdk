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
} touch_state_t;

esp_err_t touch_init(void);
esp_err_t touch_poll(touch_state_t *state);
