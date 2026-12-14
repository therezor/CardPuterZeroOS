# SPDX-License-Identifier: MIT
cmake_minimum_required(VERSION 3.20)
project(gh0st_lvgl_text_input LANGUAGES CXX)

set(LVGL_SOURCE_DIR "" CACHE PATH "LVGL 9.5 source tree, headers only")
if(NOT EXISTS "${LVGL_SOURCE_DIR}/lvgl.h")
    message(FATAL_ERROR "Set LVGL_SOURCE_DIR to the LVGL 9.5 source tree")
endif()

add_library(gh0st-lvgl-text-input SHARED
    bridge.cpp lvgl-api.cpp font-alias.cpp stock-cjk.cpp)
add_executable(gh0st-lvgl-probe probe.cpp lvgl-api.cpp)
foreach(target gh0st-lvgl-text-input gh0st-lvgl-probe)
    target_compile_features(${target} PRIVATE cxx_std_17)
    target_compile_definitions(${target} PRIVATE LV_CONF_SKIP=1)
    target_include_directories(${target} SYSTEM PRIVATE "${LVGL_SOURCE_DIR}")
    target_compile_options(${target} PRIVATE -Wall -Wextra -Wpedantic -fvisibility=hidden)
    target_link_libraries(${target} PRIVATE ${CMAKE_DL_LIBS})
endforeach()
install(TARGETS gh0st-lvgl-text-input LIBRARY DESTINATION lib/gh0st)
install(TARGETS gh0st-lvgl-probe RUNTIME DESTINATION libexec)
