#pragma once

#include <stdbool.h>
#include <stdint.h>

#include "esp_err.h"

#define IOTKIT_LCD_WIDTH CONFIG_IOTKIT_LCD_WIDTH
#define IOTKIT_LCD_HEIGHT CONFIG_IOTKIT_LCD_HEIGHT

esp_err_t display_init(void);
uint16_t *display_canvas(void);
esp_err_t display_present(void);
void display_backlight(bool enabled);
