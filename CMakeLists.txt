cmake_minimum_required(VERSION 3.16)

set(EXTRA_COMPONENT_DIRS
    "${CMAKE_CURRENT_LIST_DIR}/../sdk/embedded/esp32/idf_component"
)

include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(iot_kit_m0)
