// SPDX-License-Identifier: MIT
#include "lvgl-api.h"
#include "stock-cjk.h"

#include <cerrno>
#include <charconv>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <fcntl.h>
#include <linux/input.h>
#include <string>
#include <string_view>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>

namespace {

using namespace std::literals;

template<typename Number>
bool number(std::string_view text, Number& result) {
    if (text.empty()) return false;
    const auto parsed = std::from_chars(text.data(), text.data() + text.size(), result);
    return parsed.ec == std::errc{} && parsed.ptr == text.data() + text.size();
}

std::string_view take(std::string_view& packet) {
    const auto tab = packet.find('\t');
    const auto field = packet.substr(0, tab);
    packet = tab == packet.npos ? std::string_view{} : packet.substr(tab + 1);
    return field;
}

bool offers_text(std::string_view packet) {
    unsigned version = 0;
    if (!number(take(packet), version) || version < 5) return false;
    bool keys = false;
    bool text = false;
    while (!packet.empty()) {
        const auto word = take(packet);
        keys |= word == "keys"sv;
        text |= word == "text-input-v1"sv;
    }
    return keys && text;
}

bool valid_text(std::string_view text) {
    // The Shell link already validates UTF-8. Check again at insertion
    // so a malformed packet cannot supply control characters to LVGL.
    if (text.empty()) return false;
    while (!text.empty()) {
        const auto lead = static_cast<unsigned char>(text.front());
        if (lead >= 0x20 && lead < 0x7f) {
            text.remove_prefix(1);
            continue;
        }
        if (lead < 0xc2 || lead > 0xf4) return false;
        const size_t size = lead < 0xe0 ? 2 : lead < 0xf0 ? 3 : 4;
        if (text.size() < size) return false;
        for (size_t i = 1; i < size; ++i) {
            if ((static_cast<unsigned char>(text[i]) & 0xc0) != 0x80) return false;
        }
        const auto second = static_cast<unsigned char>(text[1]);
        if ((lead == 0xc2 && second < 0xa0) || (lead == 0xe0 && second < 0xa0) ||
            (lead == 0xed && second >= 0xa0) || (lead == 0xf0 && second < 0x90) ||
            (lead == 0xf4 && second >= 0x90)) return false;
        text.remove_prefix(size);
    }
    return true;
}

class Bridge {
public:
    Bridge() {
        const auto* requested = std::getenv("GH0ST_LVGL_TEXT_INPUT");
        if (!requested || std::strcmp(requested, "1") != 0 || geteuid() == 0) return;
        // The launcher sets this preload only for the selected app.
        unsetenv("GH0ST_LVGL_TEXT_INPUT");
        unsetenv("LD_PRELOAD");
        const auto* raw = std::getenv("GH0ST_SHELL_FD");
        int fd = -1;
        int type = 0;
        socklen_t size = sizeof(type);
        if (raw && number(std::string_view(raw), fd) && fd >= 3 &&
            getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_SEQPACKET &&
            fcntl(fd, F_SETFD, FD_CLOEXEC) == 0) {
            socket_ = fd;
            pid_ = getpid();
        }
    }

    bool handles(int fd, size_t size) {
        if (socket_ < 0 || busy_ || size != sizeof(input_event) || gettid() != pid_) return false;
        int version = 0;
        return ioctl(fd, EVIOCGVERSION, &version) == 0;
    }

    bool enabled() const { return socket_ >= 0 && getpid() == pid_; }

    enum class Result { Evdev, Empty, Key };

    Result poll(input_event& event) {
        // Only the app's UI thread uses the keyboard. Protect callbacks
        // triggered by insertion from entering the bridge a second time.
        struct Call {
            bool& busy;
            explicit Call(bool& flag) : busy(flag) { busy = true; }
            ~Call() { busy = false; }
        } call{busy_};

        if (!loaded_) {
            if (!api_.load()) {
                disconnect();
                return Result::Evdev;
            }
            loaded_ = true;
        }
        if (!api_.initialized()) return Result::Evdev;
        if (!paused_) fonts_.refresh(api_);

        for (unsigned i = 0; i < 32; ++i) {
            if (offered_ && !active_ && send("hello\t5\tkeys\ttext-input-v1"sv)) active_ = true;
            if (active_) sync_focus();

            char buffer[8192];
            const auto size = recv(socket_, buffer, sizeof(buffer), MSG_DONTWAIT | MSG_TRUNC);
            if (size < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) break;
            if (size < 0 && errno == EINTR) continue;
            if (size <= 0) {
                disconnect();
                return Result::Evdev;
            }
            if (size > static_cast<ssize_t>(sizeof(buffer))) continue;

            std::string_view packet(buffer, static_cast<size_t>(size));
            const auto verb = take(packet);
            if (verb == "hello"sv) {
                offered_ |= offers_text(packet);
            } else if (active_ && verb == "pause"sv) {
                paused_ = true;
                sync_focus();
                // The stock app still owns its draw loop. The Shell pauses
                // the process normally after its pause acknowledgement wait.
            } else if (active_ && verb == "resume"sv) {
                paused_ = false;
            } else if (active_ && !paused_ && verb == "key"sv) {
                uint16_t code = 0;
                int value = 0;
                if (number(take(packet), code) && code <= KEY_MAX &&
                    number(packet, value) && value >= 0 && value <= 2) {
                    event = {};
                    event.type = EV_KEY;
                    event.code = code;
                    event.value = value;
                    return Result::Key;
                }
            } else if (active_ && !paused_ && verb == "text-commit"sv && field_) {
                uint32_t generation = 0;
                if (number(take(packet), generation) && generation == generation_ &&
                    generation == sent_ && valid_text(packet)) {
                    api_.add_text(field_, std::string(packet).c_str());
                }
            }
        }

        return active_ ? Result::Empty : Result::Evdev;
    }

private:
    bool send(std::string_view packet) const {
        return ::send(socket_, packet.data(), packet.size(), MSG_DONTWAIT | MSG_NOSIGNAL) ==
               static_cast<ssize_t>(packet.size());
    }

    static void field_lost(lv_event_t* event) {
        auto& self = instance();
        if (self.api_.target(event) == self.field_) self.forget_field();
    }

    void forget_field() {
        if (auto* field = field_) {
            field_ = nullptr;
            api_.remove_event(field, field_lost, nullptr);
        }
    }

    void disconnect() {
        forget_field();
        close(socket_);
        socket_ = -1;
        active_ = false;
    }

    struct Focus {
        lv_obj_t* editor{};
        bool ambiguous{};
        unsigned budget{2048};
    };

    void find_focus(lv_obj_t* node, Focus& result, unsigned depth = 0) const {
        if (!node || result.ambiguous || api_.has_flag(node, LV_OBJ_FLAG_HIDDEN)) return;
        if (!result.budget || depth >= 32) {
            result.ambiguous = true;
            return;
        }
        --result.budget;
        if (api_.has_class(node, api_.textarea) && api_.has_state(node, LV_STATE_FOCUSED) &&
            !api_.has_state(node, LV_STATE_DISABLED) && api_.visible(node)) {
            // A second focused field is ambiguous even if it is restricted.
            result.ambiguous = result.editor != nullptr;
            result.editor = node;
        }
        for (uint32_t i = 0, count = api_.child_count(node); i < count && !result.ambiguous; ++i) {
            find_focus(api_.child(node, static_cast<int32_t>(i)), result, depth + 1);
        }
    }

    lv_obj_t* focused_field() const {
        Focus result;
        find_focus(api_.top(), result);
        if (!result.ambiguous && !result.editor) find_focus(api_.screen(), result);
        auto* field = result.editor;
        if (result.ambiguous || !field || api_.password(field) || api_.accepted_chars(field)) return nullptr;
        return field;
    }

    void sync_focus() {
        auto* next = paused_ ? nullptr : focused_field();
        if (field_ != next) {
            forget_field();
            if (next) {
                field_ = next;
                if (++generation_ == 0) ++generation_;
                api_.add_event(field_, field_lost, LV_EVENT_DELETE, nullptr);
                api_.add_event(field_, field_lost, LV_EVENT_DEFOCUSED, nullptr);
            }
        }

        const auto id = field_ ? generation_ : 0;
        if (sent_ != id) {
            char packet[32] = "text-focus\t";
            const auto end = std::to_chars(packet + 11, packet + sizeof(packet), id).ptr;
            if (send({packet, static_cast<size_t>(end - packet)})) sent_ = id;
        }
    }

    LvglApi api_{};
    StockCjk fonts_{};
    int socket_{-1};
    pid_t pid_{};
    bool busy_{};
    bool loaded_{};
    bool offered_{};
    bool active_{};
    bool paused_{};
    lv_obj_t* field_{};
    uint32_t generation_{};
    uint32_t sent_{};

public:
    static Bridge& instance() {
        static Bridge bridge;
        return bridge;
    }
};

} // namespace

bool lvgl_text_input_enabled() {
    return Bridge::instance().enabled();
}

extern "C" __attribute__((visibility("default"))) ssize_t read(int fd, void* buffer, size_t size) {
    using Read = decltype(&::read);
    static auto read_next = reinterpret_cast<Read>(dlsym(RTLD_NEXT, "read"));
    const int saved_errno = errno;
    auto& bridge = Bridge::instance();
    if (buffer && bridge.handles(fd, size)) {
        input_event key{};
        switch (bridge.poll(key)) {
            case Bridge::Result::Key:
                std::memcpy(buffer, &key, sizeof(key));
                errno = saved_errno;
                return sizeof(key);
            case Bridge::Result::Empty:
                errno = EAGAIN;
                return -1;
            case Bridge::Result::Evdev:
                break;
        }
    }
    errno = saved_errno;
    if (read_next) return read_next(fd, buffer, size);
    errno = ENOSYS;
    return -1;
}
