#include <linux/input.h>
int main() {
    ioctl(fd, EVIOCGRAB, 1);
    while (true) {
        lv_timer_handler();
        lv_delay_ms(5);
    }
}
