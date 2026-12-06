#include "ui.h"

#include <stddef.h>
#include <stdio.h>
#include <string.h>

#include "display.h"

#define UI_COLOR(r, g, b) \
    ((uint16_t)((((r) & 0xf8) << 8) | (((g) & 0xfc) << 3) | ((b) >> 3)))

#define COLOR_BACKGROUND UI_COLOR(10, 19, 29)
#define COLOR_BAND       UI_COLOR(19, 34, 49)
#define COLOR_BAND_ALT   UI_COLOR(17, 29, 42)
#define COLOR_DIVIDER    UI_COLOR(45, 67, 82)
#define COLOR_TEXT       UI_COLOR(234, 241, 241)
#define COLOR_MUTED      UI_COLOR(137, 158, 169)
#define COLOR_GREEN      UI_COLOR(92, 201, 144)
#define COLOR_AMBER      UI_COLOR(242, 183, 79)
#define COLOR_CYAN       UI_COLOR(94, 196, 216)
#define COLOR_RED        UI_COLOR(236, 108, 108)

#define FONT_WIDTH 5
#define FONT_HEIGHT 7
#define FONT_ADVANCE 6

typedef struct {
    char character;
    uint8_t rows[FONT_HEIGHT];
} glyph_t;

static const glyph_t FONT[] = {
    {' ', {0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00}},
    {'#', {0x0a, 0x0a, 0x1f, 0x0a, 0x1f, 0x0a, 0x0a}},
    {'-', {0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00}},
    {'.', {0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x0c}},
    {'/', {0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10}},
    {':', {0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00}},
    {'?', {0x0e, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04}},
    {'0', {0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e}},
    {'1', {0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e}},
    {'2', {0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f}},
    {'3', {0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e}},
    {'4', {0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02}},
    {'5', {0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e}},
    {'6', {0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e}},
    {'7', {0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08}},
    {'8', {0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e}},
    {'9', {0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c}},
    {'A', {0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11}},
    {'B', {0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e}},
    {'C', {0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e}},
    {'D', {0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e}},
    {'E', {0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f}},
    {'F', {0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10}},
    {'G', {0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f}},
    {'H', {0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11}},
    {'I', {0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e}},
    {'J', {0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0c}},
    {'K', {0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11}},
    {'L', {0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f}},
    {'M', {0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11}},
    {'N', {0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11}},
    {'O', {0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e}},
    {'P', {0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10}},
    {'Q', {0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d}},
    {'R', {0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11}},
    {'S', {0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e}},
    {'T', {0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04}},
    {'U', {0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e}},
    {'V', {0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04}},
    {'W', {0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a}},
    {'X', {0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11}},
    {'Y', {0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04}},
    {'Z', {0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f}},
};

static const board_info_t *s_board_info;

static void fill_rect(int x, int y, int width, int height, uint16_t color)
{
    uint16_t *canvas = display_canvas();
    if (canvas == NULL || width <= 0 || height <= 0) {
        return;
    }

    int x0 = x < 0 ? 0 : x;
    int y0 = y < 0 ? 0 : y;
    int x1 = x + width;
    int y1 = y + height;
    if (x1 > IOTKIT_LCD_WIDTH) {
        x1 = IOTKIT_LCD_WIDTH;
    }
    if (y1 > IOTKIT_LCD_HEIGHT) {
        y1 = IOTKIT_LCD_HEIGHT;
    }

    for (int py = y0; py < y1; ++py) {
        uint16_t *row = canvas + (size_t)py * IOTKIT_LCD_WIDTH;
        for (int px = x0; px < x1; ++px) {
            row[px] = color;
        }
    }
}

static const glyph_t *find_glyph(char character)
{
    if (character >= 'a' && character <= 'z') {
        character = (char)(character - 'a' + 'A');
    }

    for (size_t i = 0; i < sizeof(FONT) / sizeof(FONT[0]); ++i) {
        if (FONT[i].character == character) {
            return &FONT[i];
        }
    }
    return &FONT[6];
}

static int text_width(const char *text, int scale)
{
    const size_t length = strlen(text);
    return length == 0 ? 0 : (int)(length * FONT_ADVANCE - 1) * scale;
}

static void draw_text(int x, int y, const char *text, int scale, uint16_t color)
{
    if (text == NULL || scale <= 0) {
        return;
    }

    int cursor_x = x;
    for (const char *character = text; *character != '\0'; ++character) {
        if (cursor_x + FONT_WIDTH * scale > IOTKIT_LCD_WIDTH) {
            break;
        }

        const glyph_t *glyph = find_glyph(*character);
        for (int row = 0; row < FONT_HEIGHT; ++row) {
            for (int column = 0; column < FONT_WIDTH; ++column) {
                const bool set =
                    (glyph->rows[row] & (1u << (FONT_WIDTH - 1 - column))) != 0;
                if (set) {
                    fill_rect(cursor_x + column * scale, y + row * scale,
                              scale, scale, color);
                }
            }
        }
        cursor_x += FONT_ADVANCE * scale;
    }
}

static uint16_t link_color(iotkit_link_state_t state)
{
    switch (state) {
    case IOTKIT_LINK_ONLINE:
        return COLOR_GREEN;
    case IOTKIT_LINK_CONNECTING:
        return COLOR_CYAN;
    case IOTKIT_LINK_ERROR:
        return COLOR_RED;
    case IOTKIT_LINK_NOT_CONFIGURED:
    case IOTKIT_LINK_OFFLINE:
    default:
        return COLOR_AMBER;
    }
}

static void draw_link_band(int y, const char *label,
                           iotkit_link_state_t state, const char *detail,
                           uint16_t band_color)
{
    const uint16_t accent = link_color(state);
    fill_rect(0, y, IOTKIT_LCD_WIDTH, 44, band_color);
    fill_rect(0, y, 5, 44, accent);
    draw_text(16, y + 5, label, 1, COLOR_MUTED);
    draw_text(16, y + 16, transport_link_text(state), 2, accent);
    draw_text(16, y + 33, detail != NULL && detail[0] != '\0' ? detail : "-",
              1, COLOR_MUTED);
}

esp_err_t ui_init(const board_info_t *board_info)
{
    if (board_info == NULL || display_canvas() == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    s_board_info = board_info;
    return ESP_OK;
}

void ui_render(const transport_status_t *transport, const touch_state_t *touch)
{
    if (transport == NULL || touch == NULL || s_board_info == NULL) {
        return;
    }

    fill_rect(0, 0, IOTKIT_LCD_WIDTH, IOTKIT_LCD_HEIGHT, COLOR_BACKGROUND);

    draw_text(12, 10, "IOT KIT M0", 2, COLOR_TEXT);
    draw_text(12, 34, "HARDWARE BRING-UP", 1, COLOR_MUTED);
    fill_rect(12, 52, IOTKIT_LCD_WIDTH - 24, 1, COLOR_DIVIDER);

    draw_link_band(63, "WIFI", transport->wifi, transport->wifi_detail,
                   COLOR_BAND);
    draw_link_band(112, "MQTT", transport->mqtt, transport->mqtt_detail,
                   COLOR_BAND_ALT);

    draw_text(12, 164, "DEVICE", 1, COLOR_MUTED);
    draw_text(12, 176, s_board_info->device_id, 2, COLOR_TEXT);

    char touch_header[32];
    snprintf(touch_header, sizeof(touch_header), "TOUCH DIAG #%lu",
             (unsigned long)transport->touch_count);
    draw_text(12, 196, touch_header, 1, COLOR_CYAN);

    char irq_text[32];
    snprintf(irq_text, sizeof(irq_text), "IRQ %d PRESSED %d",
             touch->irq_level, touch->pressed ? 1 : 0);
    draw_text(12, 210, irq_text, 1,
              touch->pressed ? COLOR_GREEN : COLOR_AMBER);

    char raw_text[40];
    snprintf(raw_text, sizeof(raw_text), "RAW X %u Y %u", touch->raw_x,
             touch->raw_y);
    draw_text(12, 224, raw_text, 1, COLOR_TEXT);

    char z_text[40];
    snprintf(z_text, sizeof(z_text), "Z1 %u Z2 %u", touch->z1, touch->z2);
    draw_text(12, 238, z_text, 1, COLOR_TEXT);

    fill_rect(12, 254, IOTKIT_LCD_WIDTH - 24, 1, COLOR_DIVIDER);
    draw_text(12, 262, "LATEST EVENT", 1, COLOR_MUTED);
    draw_text(12, 276, transport->last_event[0] != '\0'
                            ? transport->last_event
                            : "NONE",
              1, COLOR_TEXT);

    fill_rect(0, IOTKIT_LCD_HEIGHT - 28, IOTKIT_LCD_WIDTH, 28,
              COLOR_BAND_ALT);
    const char *footer = "M0 / TOUCH DIAG";
    const int footer_width = text_width(footer, 1);
    draw_text((IOTKIT_LCD_WIDTH - footer_width) / 2,
              IOTKIT_LCD_HEIGHT - 18, footer, 1, COLOR_MUTED);
}
