/* The tour: a list, chips, commands, a dialog, jobs and a timer. The
 * same page in Rust (../languages.rs), C++ and Python; the test runs each
 * with one script and wants the same last frame from all four. */
#include "gh0st_app.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { RENAME = 1, NIGHT = 2, ASK = 7 };

typedef struct {
    gh0st_list *list;
    bool night, ticked;
    int count;
    char name[256];
    char line[256];
    char tool[256];
    uint64_t tool_job;
} tour;

static gh0st_str s(const char *z) { return (gh0st_str){z, strlen(z)}; }

static void copy(char *dst, gh0st_str src) {
    size_t n = src.len < 255 ? src.len : 255;
    memcpy(dst, src.ptr, n);
    dst[n] = 0;
}

static void destroy(void *u) {
    tour *t = u;
    gh0st_list_free(t->list);
    free(t);
}

static void title(void *u, gh0st_text *out) {
    (void)u;
    gh0st_text_set(out, GH0ST_LIT("Tour"));
}

static void bars(void *u, gh0st_bars *b) {
    (void)u;
    gh0st_bars_chip(b, 5, GH0ST_LIT("plus"), GH0ST_LIT("More"), 0);
}

static void commands(void *u, gh0st_commands *c) {
    tour *t = u;
    gh0st_commands_action(c, RENAME, GH0ST_LIT("Rename"));
    gh0st_commands_keys(c, GH0ST_LIT("r"));
    gh0st_commands_toggle(c, NIGHT, GH0ST_LIT("Night"), t->night);
    gh0st_commands_keys(c, GH0ST_LIT("n"));
}

static void start(void *u, gh0st_cx *cx) {
    tour *t = u;
    gh0st_str argv[] = {GH0ST_LIT("echo"), GH0ST_LIT("from a job")};
    gh0st_cx_spawn(cx, argv, 2);
    gh0st_str scan[] = {GH0ST_LIT("nmap"), GH0ST_LIT("-sn"), GH0ST_LIT("10.0.0.0/24")};
    t->tool_job = gh0st_cx_net_tool(cx, scan, 3);
    gh0st_cx_after(cx, 100);
}

static void ask(tour *t, gh0st_cx *cx) {
    gh0st_dialog d = {.size = sizeof d,
                      .kind = GH0ST_DIALOG_TEXT,
                      .title = GH0ST_LIT("Rename"),
                      .placeholder = GH0ST_LIT("name"),
                      .value = s(t->name),
                      .yes = GH0ST_LIT("rename")};
    gh0st_cx_ask(cx, ASK, &d);
}

static void key(void *u, gh0st_cx *cx, const gh0st_key *k) {
    tour *t = u;
    if (k->kind == GH0ST_KEY_SOFT && k->code == 5) {
        t->count++;
        return;
    }
    gh0st_action a;
    if (!gh0st_list_key(t->list, k, &a)) return;
    if (a.kind == GH0ST_ACTION_OPEN && a.index == 1) ask(t, cx);
    if (a.index == 0) t->night = !t->night;
}

static void command(void *u, gh0st_cx *cx, uint32_t id, const gh0st_step *step) {
    tour *t = u;
    (void)step;
    if (id == RENAME) ask(t, cx);
    if (id == NIGHT) t->night = !t->night;
}

static void answer(void *u, gh0st_cx *cx, uint32_t id, uint32_t kind, const gh0st_str *text) {
    tour *t = u;
    (void)cx;
    if (id == ASK && kind == GH0ST_ANSWER_YES) copy(t->name, *text);
}

static void timer(void *u, gh0st_cx *cx, uint64_t id) {
    tour *t = u;
    (void)cx;
    (void)id;
    t->ticked = true;
}

static void job(void *u, gh0st_cx *cx, uint64_t id, const gh0st_job_event *e) {
    tour *t = u;
    (void)cx;
    if (e->kind == GH0ST_JOB_LINE) copy(id == t->tool_job ? t->tool : t->line, e->line);
}

static gh0st_row row(uint32_t kind, const char *label) {
    gh0st_row r = {.size = sizeof r, .kind = kind, .label = s(label)};
    return r;
}

static void draw(void *u, gh0st_ui *ui) {
    tour *t = u;
    char count[16];
    snprintf(count, sizeof count, "%d", t->count);
    gh0st_row rows[5];
    rows[0] = row(GH0ST_ROW_TOGGLE, "Night");
    rows[0].flags = t->night ? GH0ST_ROW_ON : 0;
    rows[0].icon = GH0ST_LIT("sun");
    rows[1] = row(GH0ST_ROW_LINK, "Rename");
    rows[1].value = s(t->name);
    rows[2] = row(GH0ST_ROW_INFO, "Count");
    rows[2].value = s(count);
    rows[3] = row(GH0ST_ROW_INFO, t->line);
    rows[3].value = s(t->tool);
    rows[4] = row(GH0ST_ROW_TEXT, t->ticked ? "Ticked" : "Waiting");
    gh0st_ui_list(ui, t->list, rows, 5);
}

static const gh0st_page_vtable vt = {
    .size = sizeof vt,
    .destroy = destroy,
    .title = title,
    .draw = draw,
    .bars = bars,
    .commands = commands,
    .start = start,
    .key = key,
    .command = command,
    .answer = answer,
    .timer = timer,
    .job = job,
};

int main(int argc, char **argv) {
    tour *t = calloc(1, sizeof *t);
    t->list = gh0st_list_new(false);
    strcpy(t->name, "Ann");
    return gh0st_run_args(&vt, t, argc, argv);
}
