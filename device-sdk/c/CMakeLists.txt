cmake_minimum_required(VERSION 3.16)
project(iot_device_c LANGUAGES C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

add_library(iot-device-c STATIC src/iot_device.c)
target_include_directories(iot-device-c PUBLIC include PRIVATE src)
target_compile_options(iot-device-c PRIVATE -Wall -Wextra -Werror)

add_executable(iot-vector-runner tests/vector_runner.c)
target_link_libraries(iot-vector-runner PRIVATE iot-device-c)
target_compile_options(iot-vector-runner PRIVATE -Wall -Wextra -Werror)

enable_testing()
set(VECTOR_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../protocol/vectors/v0.1.0")
add_test(NAME vectors-frame-roundtrip
         COMMAND iot-vector-runner "${VECTOR_ROOT}" roundtrip)
add_test(NAME vectors-invalid-frames
         COMMAND iot-vector-runner "${VECTOR_ROOT}" invalid)
