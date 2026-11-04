cmake_minimum_required(VERSION 3.16)
project(iot_device_c LANGUAGES C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

add_library(iot-device-c STATIC
    src/iot_device.c
    src/iot_gcode.c
    src/iot_projection.c
    src/iot_runtime.c
)
target_include_directories(iot-device-c PUBLIC include PRIVATE src)
target_compile_options(iot-device-c PRIVATE -Wall -Wextra -Werror)
if(NOT MSVC)
    target_link_libraries(iot-device-c PUBLIC m)
endif()

add_executable(iot-vector-runner tests/vector_runner.c)
target_link_libraries(iot-vector-runner PRIVATE iot-device-c)
target_compile_options(iot-vector-runner PRIVATE -Wall -Wextra -Werror)

add_executable(iot-runtime-test tests/runtime_test.c)
target_link_libraries(iot-runtime-test PRIVATE iot-device-c)
target_compile_options(iot-runtime-test PRIVATE -Wall -Wextra -Werror)

enable_testing()
set(VECTOR_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../protocol/vectors/v0.1.0")
set(MAKER_SAMPLE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../maker-kit/desktop-studio/docs/spec/v9-core-decouple-raster25d/sample-raster.gcode")
add_test(NAME vectors-frame-roundtrip
         COMMAND iot-vector-runner "${VECTOR_ROOT}" roundtrip)
add_test(NAME vectors-invalid-frames
         COMMAND iot-vector-runner "${VECTOR_ROOT}" invalid)
add_test(NAME virtual-runtime COMMAND iot-runtime-test "${MAKER_SAMPLE}")
