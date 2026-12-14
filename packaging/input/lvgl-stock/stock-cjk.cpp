// SPDX-License-Identifier: MIT
#include "stock-cjk.h"
#include "cjk-font-files.h"

#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

namespace {

bool is_cjk(uint32_t letter) {
    return (letter >= 0x3000 && letter <= 0x30ff) ||
           (letter >= 0x3400 && letter <= 0x9fff) ||
           (letter >= 0xf900 && letter <= 0xfaff) ||
           (letter >= 0xff01 && letter <= 0xff60) ||
           (letter >= 0x20000 && letter <= 0x323af);
}

} // namespace

decltype(&lv_event_get_user_data) StockCjk::event_data_{};

StockCjk::StockCjk()
    : compact_{cjk_font::Pixel12}, large_{cjk_font::Pixel16}, noto_{cjk_font::Noto} {}

const void* StockCjk::FontFile::map() {
    if (tried) return data;
    tried = true;
    const int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return nullptr;
    struct stat info{};
    if (fstat(fd, &info) == 0 && S_ISREG(info.st_mode) && info.st_size > 0 &&
        info.st_size <= 32 * 1024 * 1024) {
        size = static_cast<size_t>(info.st_size);
        const auto* bytes = mmap(nullptr, size, PROT_READ, MAP_PRIVATE, fd, 0);
        if (bytes != MAP_FAILED) data = bytes;
    }
    close(fd);
    return data;
}

StockCjk::FontFile::~FontFile() {
    if (data) munmap(const_cast<void*>(data), size);
}

const lv_font_t* StockCjk::Face::with_fallback(const lv_font_t* fallback) {
    if (!source) return fallback;
    font = *source;
    font.get_glyph_dsc = glyph;
    font.fallback = fallback;
    return &font;
}

bool StockCjk::Face::glyph(const lv_font_t* font, lv_font_glyph_dsc_t* out,
                           uint32_t letter, uint32_t next) {
    const auto* face = reinterpret_cast<const Face*>(font);
    // Keep Latin, symbols and the app's icon glyphs in the original face.
    return is_cjk(letter) && face->source->get_glyph_dsc(face->source, out, letter, next);
}

bool StockCjk::keep_metrics(const lv_font_t*, lv_font_glyph_dsc_t*, uint32_t, uint32_t) {
    // The app keeps its line height and baseline. LVGL resolves the
    // actual glyph and bitmap through the chain below it.
    return false;
}

lv_font_t* StockCjk::create(FontFile& file, uint32_t pixels) {
    // ZeroGM already has FreeType. TaskZero links Tiny TTF and reads
    // embedded font data, so give it the same system files via mmap.
    if (api_->freetype_font) {
        return access(file.path, R_OK) == 0
            ? api_->freetype_font(file.path, 0, pixels, 0)
            : nullptr;
    }
    const auto* data = file.map();
    return data ? api_->tiny_font(data, file.size, static_cast<int32_t>(pixels)) : nullptr;
}

const lv_font_t* StockCjk::for_font(const lv_font_t* original) {
    if (!original || original->get_glyph_dsc == keep_metrics) return original;
    if (const auto it = chains_.find(original); it != chains_.end()) return &it->second->metrics;
    const bool large = original->line_height > 16;
    auto& fonts = faces_[large];
    if (!fonts.loaded) {
        fonts.loaded = true;
        const uint32_t size = large ? 16 : 12;
        fonts.pixel = create(large ? large_ : compact_, size);
        fonts.noto = create(noto_, size);
    }
    if (!fonts.pixel && !fonts.noto) return original;

    auto chain = std::make_unique<Chain>();
    chain->metrics = *original;
    chain->metrics.get_glyph_dsc = keep_metrics;
    chain->noto.source = fonts.noto;
    chain->pixel.source = fonts.pixel;
    chain->metrics.fallback = chain->pixel.with_fallback(chain->noto.with_fallback(original));
    const auto* result = &chain->metrics;
    chains_.emplace(original, std::move(chain));
    return result;
}

void StockCjk::style_text(lv_obj_t* node, unsigned depth, unsigned& budget) {
    if (!node || !budget || depth >= 32) return;
    --budget;
    if (api_->has_class(node, api_->textarea) || (api_->label && api_->has_class(node, api_->label))) {
        const auto* old = static_cast<const lv_font_t*>(api_->style(node, LV_PART_MAIN, LV_STYLE_TEXT_FONT).ptr);
        if (const auto* font = for_font(old); font && font != old) api_->set_font(node, font, LV_PART_MAIN);
    }
    for (uint32_t i = 0, count = api_->child_count(node); i < count && budget; ++i) {
        style_text(api_->child(node, static_cast<int32_t>(i)), depth + 1, budget);
    }
}

void StockCjk::view_changed(lv_event_t* event) {
    auto* self = static_cast<StockCjk*>(event_data_(event));
    if (self->api_->event_code(event) == LV_EVENT_DELETE) {
        const auto* node = self->api_->target(event);
        if (node == self->screen_) self->screen_ = nullptr;
        if (node == self->top_) self->top_ = nullptr;
    }
    self->pending_ = true;
}

void StockCjk::watch(lv_obj_t*& node, lv_obj_t* current) {
    if (node == current) return;
    if (node) api_->remove_event(node, view_changed, this);
    node = current;
    if (node) {
        api_->add_event(node, view_changed, LV_EVENT_CHILD_CREATED, this);
        api_->add_event(node, view_changed, LV_EVENT_DELETE, this);
    }
    pending_ = true;
}

void StockCjk::refresh(const LvglApi& api) {
    if (!api.style || !api.set_font || !api.event_code || !api.event_user_data ||
        (!api.freetype_font && !api.tiny_font)) return;
    api_ = &api;
    event_data_ = api.event_user_data;
    watch(screen_, api.screen());
    watch(top_, api.top());
    if (!pending_) return;
    pending_ = false;
    // Walk when LVGL opens a screen or creates widgets, without a second
    // polling loop. Apply styles after app callbacks have built the view.
    unsigned budget = 2048;
    style_text(top_, 0, budget);
    style_text(screen_, 0, budget);
}
