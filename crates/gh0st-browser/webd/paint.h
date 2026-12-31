// A page's picture on the panel: shrunk or as it is, in the panel's colours.
#pragma once

#include "platform.h"

namespace webd {

// A page is laid out this many screens wide and tall, as on a computer.
const int WIDE = 3;

// `f` from (left, top) as `w` by `h` RGB565: `whole`, WIDE by WIDE of its
// pixels to one, or one to one. Rows it doesn't have take the colour of its
// top or its foot.
void paint(const Frame &f, int left, int top, bool whole, int w, int h, uint16_t *out);

} // namespace webd
