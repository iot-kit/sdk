idf_component_register(
    SRCS
        "app_main.c"
        "board_info.c"
        "display.c"
        "touch.c"
        "transport.c"
        "ui.c"
    INCLUDE_DIRS "."
    REQUIRES
        driver
        esp_event
        esp_lcd
        esp_netif
        esp_psram
        esp_timer
        esp_wifi
        idf_component
        json
        mqtt
        nvs_flash
        spi_flash
)

target_compile_options(${COMPONENT_LIB} PRIVATE -Wall -Wextra -Werror)
