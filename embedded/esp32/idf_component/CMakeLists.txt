set(sdk_root "${CMAKE_CURRENT_LIST_DIR}/../../..")
set(ffi_archive "${sdk_root}/dist/esp32/libiot_device_ffi.a")
set(ffi_include_dir "${sdk_root}/crates/device-ffi/include")

idf_component_register(INCLUDE_DIRS "${ffi_include_dir}")

if(CONFIG_IOT_DEVICE_FFI_ENABLED)
    if(NOT EXISTS "${ffi_archive}")
        message(FATAL_ERROR
            "Missing ${ffi_archive}. Run ${sdk_root}/embedded/esp32/build.sh first.")
    endif()

    add_library(iot_device_ffi STATIC IMPORTED)
    set_target_properties(iot_device_ffi PROPERTIES
        IMPORTED_LOCATION "${ffi_archive}"
        INTERFACE_INCLUDE_DIRECTORIES "${ffi_include_dir}"
    )
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${ffi_archive}")
    target_link_libraries(${COMPONENT_LIB} INTERFACE iot_device_ffi)
endif()
