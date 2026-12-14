// SPDX-License-Identifier: MIT
#include "lvgl-api.h"

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstring>
#include <elf.h>
#include <fcntl.h>
#include <link.h>
#include <string_view>
#include <sys/mman.h>
#include <sys/stat.h>
#include <type_traits>
#include <unistd.h>

namespace {

using Address = std::uintptr_t;

class Executable {
public:
    explicit Executable(const char* path) {
        const int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
        if (fd < 0) return;
        struct stat stat{};
        if (fstat(fd, &stat) == 0 && S_ISREG(stat.st_mode) &&
            stat.st_size >= static_cast<off_t>(sizeof(Elf64_Ehdr)) &&
            stat.st_size <= 128 * 1024 * 1024) {
            size_ = static_cast<size_t>(stat.st_size);
            auto* data = mmap(nullptr, size_, PROT_READ, MAP_PRIVATE, fd, 0);
            if (data != MAP_FAILED) bytes_ = static_cast<const char*>(data);
        }
        close(fd);
    }

    ~Executable() {
        if (bytes_) munmap(const_cast<char*>(bytes_), size_);
    }

    Executable(const Executable&) = delete;
    Executable& operator=(const Executable&) = delete;

    template<typename T>
    const T* at(size_t offset, size_t count = 1) const {
        if (!bytes_ || offset > size_ || count > (size_ - offset) / sizeof(T) ||
            offset % alignof(T)) return nullptr;
        return reinterpret_cast<const T*>(bytes_ + offset);
    }

    bool contains(std::string_view word) const {
        return bytes_ && std::string_view(bytes_, size_).find(word) != std::string_view::npos;
    }

private:
    const char* bytes_{};
    size_t size_{};
};

struct Image {
    Address base{};
    const Elf64_Phdr* segments{};
    size_t count{};

    bool contains(Address offset, unsigned flags) const {
        for (size_t i = 0; i < count; ++i) {
            const auto& p = segments[i];
            if (p.p_type == PT_LOAD && (p.p_flags & flags) == flags &&
                offset >= p.p_vaddr && offset - p.p_vaddr < p.p_memsz) return true;
        }
        return false;
    }
};

int main_image(dl_phdr_info* info, size_t, void* data) {
    if (info->dlpi_name && *info->dlpi_name) return 0;
    *static_cast<Image*>(data) = {info->dlpi_addr, info->dlpi_phdr, info->dlpi_phnum};
    return 1;
}

struct Binding {
    std::string_view name;
    unsigned type;
    bool required{true};
    Address address{};
};

template<size_t N>
bool resolve(const Executable& file, std::array<Binding, N>& bindings, bool running) {
    const auto* header = file.at<Elf64_Ehdr>(0);
    if (!header || std::memcmp(header->e_ident, ELFMAG, SELFMAG) != 0 ||
        header->e_ident[EI_CLASS] != ELFCLASS64 || header->e_ident[EI_DATA] != ELFDATA2LSB ||
        header->e_machine != EM_AARCH64 || header->e_type != ET_DYN ||
        header->e_shentsize != sizeof(Elf64_Shdr)) return false;
    const auto* sections = file.at<Elf64_Shdr>(header->e_shoff, header->e_shnum);
    if (!sections) return false;

    Image image;
    if (running) {
        dl_iterate_phdr(main_image, &image);
    } else {
        if (header->e_phentsize != sizeof(Elf64_Phdr)) return false;
        const auto* segments = file.at<Elf64_Phdr>(header->e_phoff, header->e_phnum);
        if (!segments) return false;
        image = {0, segments, header->e_phnum};
    }
    for (size_t i = 0; i < header->e_shnum; ++i) {
        const auto& sym = sections[i];
        if (sym.sh_type != SHT_SYMTAB || sym.sh_link >= header->e_shnum ||
            sym.sh_entsize != sizeof(Elf64_Sym) || sym.sh_size % sizeof(Elf64_Sym)) continue;
        const auto count = sym.sh_size / sizeof(Elf64_Sym);
        const auto* symbols = file.at<Elf64_Sym>(sym.sh_offset, count);
        const auto& names = sections[sym.sh_link];
        const auto* strings = file.at<char>(names.sh_offset, names.sh_size);
        if (!symbols || !strings || names.sh_type != SHT_STRTAB) continue;

        size_t remaining = bindings.size();
        for (size_t j = 0; j < count; ++j) {
            const auto& entry = symbols[j];
            if (!entry.st_value || entry.st_shndx == SHN_UNDEF ||
                entry.st_shndx >= header->e_shnum || entry.st_name >= names.sh_size) continue;
            const unsigned type = ELF64_ST_TYPE(entry.st_info);
            if (type != STT_FUNC && type != STT_OBJECT) continue;
            const auto* name = strings + entry.st_name;
            const auto* end = static_cast<const char*>(std::memchr(name, '\0', names.sh_size - entry.st_name));
            if (!end) continue;
            const std::string_view text(name, end - name);
            for (auto& item : bindings) {
                if (item.address || item.type != type || item.name != text ||
                    !image.contains(entry.st_value, type == STT_FUNC ? PF_X : PF_R)) continue;
                item.address = image.base + entry.st_value;
                if (--remaining == 0) return true;
            }
        }
        if (std::all_of(bindings.begin(), bindings.end(), [](const Binding& item) {
                return item.address || !item.required;
            })) return true;
        for (auto& item : bindings) item.address = 0;
    }
    return false;
}

auto editor_bindings() {
    return std::array{
        Binding{"lv_is_initialized", STT_FUNC},
        Binding{"lv_screen_active", STT_FUNC},
        Binding{"lv_layer_top", STT_FUNC},
        Binding{"lv_obj_get_child_count", STT_FUNC},
        Binding{"lv_obj_get_child", STT_FUNC},
        Binding{"lv_obj_has_class", STT_FUNC},
        Binding{"lv_obj_has_flag", STT_FUNC},
        Binding{"lv_obj_has_state", STT_FUNC},
        Binding{"lv_obj_is_visible", STT_FUNC},
        Binding{"lv_obj_add_event_cb", STT_FUNC},
        Binding{"lv_obj_remove_event_cb_with_user_data", STT_FUNC},
        Binding{"lv_event_get_target", STT_FUNC},
        Binding{"lv_textarea_get_password_mode", STT_FUNC},
        Binding{"lv_textarea_get_accepted_chars", STT_FUNC},
        Binding{"lv_textarea_add_text", STT_FUNC},
        Binding{"lv_textarea_class", STT_OBJECT},
        Binding{"lv_obj_get_style_prop", STT_FUNC, false},
        Binding{"lv_obj_set_style_text_font", STT_FUNC, false},
        Binding{"lv_event_get_user_data", STT_FUNC, false},
        Binding{"lv_event_get_code", STT_FUNC, false},
        Binding{"lv_label_class", STT_OBJECT, false},
        Binding{"lv_tiny_ttf_create_data", STT_FUNC, false},
        Binding{"lv_freetype_font_create", STT_FUNC, false},
    };
}

bool owns_input(const Executable& file) {
    // Clients of a native text protocol own their input connection.
    return file.contains("text-input-v1") ||
           (file.contains("CPY1") && file.contains("engine.sock"));
}

} // namespace

bool stock_lvgl_candidate(const char* path) {
    const Executable file(path);
    auto bindings = editor_bindings();
    return resolve(file, bindings, false) && !owns_input(file);
}

bool LvglApi::load() {
    // Resolve names in the running executable, whose LVGL is static.
    // The same public ABI is checked again before taking keyboard events.
    auto bindings = editor_bindings();
    const Executable file("/proc/self/exe");
    if (!resolve(file, bindings, true) || owns_input(file)) return false;

    size_t i = 0;
    auto bind = [&bindings, &i](auto& member) {
        using Pointer = std::remove_reference_t<decltype(member)>;
        member = reinterpret_cast<Pointer>(bindings[i++].address);
    };
    bind(initialized);
    bind(screen);
    bind(top);
    bind(child_count);
    bind(child);
    bind(has_class);
    bind(has_flag);
    bind(has_state);
    bind(visible);
    bind(add_event);
    bind(remove_event);
    bind(target);
    bind(password);
    bind(accepted_chars);
    bind(add_text);
    bind(textarea);
    bind(style);
    bind(set_font);
    bind(event_user_data);
    bind(event_code);
    bind(label);
    bind(tiny_font);
    bind(freetype_font);
    return true;
}
