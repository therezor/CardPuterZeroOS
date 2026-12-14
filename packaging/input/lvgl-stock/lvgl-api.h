// SPDX-License-Identifier: MIT
#pragma once

#include <lvgl.h>

struct LvglApi {
    decltype(&lv_is_initialized) initialized{};
    decltype(&lv_screen_active) screen{};
    decltype(&lv_layer_top) top{};
    decltype(&lv_obj_get_child_count) child_count{};
    decltype(&lv_obj_get_child) child{};
    decltype(&lv_obj_has_class) has_class{};
    decltype(&lv_obj_has_flag) has_flag{};
    decltype(&lv_obj_has_state) has_state{};
    decltype(&lv_obj_is_visible) visible{};
    decltype(&lv_obj_add_event_cb) add_event{};
    decltype(&lv_obj_remove_event_cb_with_user_data) remove_event{};
    decltype(&lv_event_get_target) target{};
    decltype(&lv_textarea_get_password_mode) password{};
    decltype(&lv_textarea_get_accepted_chars) accepted_chars{};
    decltype(&lv_textarea_add_text) add_text{};
    const lv_obj_class_t* textarea{};
    decltype(&lv_obj_get_style_prop) style{};
    decltype(&lv_obj_set_style_text_font) set_font{};
    decltype(&lv_event_get_user_data) event_user_data{};
    decltype(&lv_event_get_code) event_code{};
    const lv_obj_class_t* label{};
    using TinyFont = lv_font_t* (*)(const void*, size_t, int32_t);
    using FreetypeFont = lv_font_t* (*)(const char*, int, uint32_t, int);
    TinyFont tiny_font{};
    FreetypeFont freetype_font{};

    bool load();
};

bool stock_lvgl_candidate(const char* path);
