# gh0st-webd, WebKit behind the Browser app:
#   make O=OUT      the helper, the stub libEGL it runs with and the blocker
# Everything is written under O, so the sources may be read-only. The link
# and ring sources are shared with the other helpers, in native/av.

O ?= build
NATIVE ?= $(abspath ../../../native/av)
VPATH = $(NATIVE)
CXX ?= c++
CC ?= cc
CXXFLAGS ?= -O2
CXXFLAGS += -std=c++20 -Wall -Wextra -MMD -MP -I. -I$(NATIVE) -I$(O)
LIBS := wpe-webkit-2.0 wpe-platform-2.0
DEP_CFLAGS ?= $(shell pkg-config --cflags $(LIBS))
DEP_LIBS ?= $(shell pkg-config --libs $(LIBS))

all: $(O)/gh0st-webd $(O)/libEGL.so.1 $(O)/ext/libgh0st-block.so

$(O)/gh0st-webd: $(addprefix $(O)/,main.o web.o asks.o sites.o tabs.o platform.o link.o ring.o)
	$(CXX) -s -o $@ $^ $(LDFLAGS) $(DEP_LIBS) -Wl,--as-needed

$(O)/web.o: $(O)/page_js.inc

$(O)/page_js.inc: page.js | $(O)
	od -An -v -tx1 $< | sed 's/ \([0-9a-f][0-9a-f]\)/0x\1,/g; $$ s/,$$//' > $@

$(O)/libEGL.so.1: egl.c | $(O)
	$(CC) -Os -Wall -shared -fPIC -fvisibility=hidden -s -Wl,-soname,libEGL.so.1 -o $@ $<

# WebKit loads every library in this folder into its web process.
$(O)/ext/libgh0st-block.so: block.c | $(O)
	mkdir -p $(O)/ext
	$(CC) -O2 -std=gnu17 -Wall -Wextra -shared -fPIC -fvisibility=hidden -s -o $@ $< \
	    $(shell pkg-config --cflags wpe-web-process-extension-2.0 libsoup-3.0) \
	    -Wl,--as-needed $(shell pkg-config --libs wpe-web-process-extension-2.0 libsoup-3.0)

$(O)/%.o: %.cpp | $(O)
	$(CXX) $(CXXFLAGS) $(DEP_CFLAGS) -c -o $@ $<

$(O):
	mkdir -p $@

clean:
	rm -rf $(O)

.PHONY: all clean
-include $(wildcard $(O)/*.d)
