#pragma once

#include "board_info.h"
#include "esp_err.h"
#include "touch.h"
#include "transport.h"

esp_err_t ui_init(const board_info_t *board_info);
void ui_render(const transport_status_t *transport, const touch_state_t *touch);
