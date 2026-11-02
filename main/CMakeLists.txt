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
        esp_lcd
        esp_psram
        esp_timer
        spi_flash
)

target_compile_options(${COMPONENT_LIB} PRIVATE -Wall -Wextra -Werror)
