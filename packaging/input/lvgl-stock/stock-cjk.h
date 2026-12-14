// SPDX-License-Identifier: MIT
#pragma once

#include "lvgl-api.h"

#include <array>
#include <memory>
#include <unordered_map>

class StockCjk {
public:
    void refresh(const LvglApi& api);

private:
    struct FontFile {
        const char* path;
        const void* data{};
        size_t size{};
        bool tried{};

        const void* map();
        ~FontFile();
    };

    struct Face {
        lv_font_t font{};
        const lv_font_t* source{};

        const lv_font_t* with_fallback(const lv_font_t* fallback);
        static bool glyph(const lv_font_t* font, lv_font_glyph_dsc_t* out,
                          uint32_t letter, uint32_t next);
    };

    struct Chain {
        lv_font_t metrics{};
        Face pixel{};
        Face noto{};
    };

    struct NativeFonts {
        const lv_font_t* pixel{};
        const lv_font_t* noto{};
        bool loaded{};
    };

    void watch(lv_obj_t*& node, lv_obj_t* current);
    void style_text(lv_obj_t* node, unsigned depth, unsigned& budget);
    lv_font_t* create(FontFile& file, uint32_t pixels);
    const lv_font_t* for_font(const lv_font_t* original);
    static void view_changed(lv_event_t* event);
    static bool keep_metrics(const lv_font_t*, lv_font_glyph_dsc_t*, uint32_t, uint32_t);
    static decltype(&lv_event_get_user_data) event_data_;

    const LvglApi* api_{};
    lv_obj_t* screen_{};
    lv_obj_t* top_{};
    bool pending_{true};
    std::array<NativeFonts, 2> faces_{};
    std::unordered_map<const lv_font_t*, std::unique_ptr<Chain>> chains_;
    FontFile compact_;
    FontFile large_;
    FontFile noto_;

public:
    StockCjk();
};
