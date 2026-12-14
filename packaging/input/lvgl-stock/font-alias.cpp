// SPDX-License-Identifier: MIT
#include "cjk-font-files.h"

#include <cerrno>
#include <cstdarg>
#include <cstring>
#include <dlfcn.h>
#include <fcntl.h>
#include <sys/stat.h>

bool lvgl_text_input_enabled();

namespace {

const char* missing_template_font(const char* path) {
    // Older M5 Template releases ask for these absolute paths.
    // Use the OS CJK font only if the stock file is missing.
    if (path && (std::strcmp(path, "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc") == 0 ||
                 std::strcmp(path, "/usr/share/fonts/opentype/noto/NotoSansCJK-Medium.ttc") == 0) &&
        lvgl_text_input_enabled()) {
        return cjk_font::Noto;
    }
    return nullptr;
}

} // namespace

extern "C" __attribute__((visibility("default"))) int stat(const char* path,
                                                             struct stat* result) noexcept {
    static auto next = reinterpret_cast<decltype(&::stat)>(dlsym(RTLD_NEXT, "stat"));
    if (!next) {
        errno = ENOSYS;
        return -1;
    }
    const int found = next(path, result);
    if (found < 0 && errno == ENOENT) {
        if (const char* fallback = missing_template_font(path)) return next(fallback, result);
    }
    return found;
}

extern "C" __attribute__((visibility("default"))) int open(const char* path, int flags, ...) {
    static auto next = reinterpret_cast<decltype(&::open)>(dlsym(RTLD_NEXT, "open"));
    if (!next) {
        errno = ENOSYS;
        return -1;
    }

    if ((flags & O_CREAT) || (flags & O_TMPFILE) == O_TMPFILE) {
        va_list args;
        va_start(args, flags);
        const auto mode = va_arg(args, mode_t);
        va_end(args);
        return next(path, flags, mode);
    }
    const int fd = next(path, flags);
    if (fd < 0 && errno == ENOENT && (flags & O_ACCMODE) == O_RDONLY) {
        if (const char* fallback = missing_template_font(path)) return next(fallback, flags);
    }
    return fd;
}
