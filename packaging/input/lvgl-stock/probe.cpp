// SPDX-License-Identifier: MIT
#include "lvgl-api.h"

int main(int argc, char** argv) {
    return argc == 2 && stock_lvgl_candidate(argv[1]) ? 0 : 1;
}
