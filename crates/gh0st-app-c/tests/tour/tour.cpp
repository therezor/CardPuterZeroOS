// The tour in C++: lambdas for the dialog, the timer and the jobs.
#include "gh0st_app.hpp"

#include <string>

namespace {

constexpr uint32_t RENAME = 1;
constexpr uint32_t NIGHT = 2;

struct Tour : gh0st::Page {
    gh0st::List list;
    bool night = false, ticked = false;
    int count = 0;
    std::string name = "Ann", line, tool;

    std::string_view title() const override { return "Tour"; }

    void bars(gh0st::Bars &b) const override { b.chip(5, "plus", "More"); }

    void commands(gh0st::Commands &c) const override {
        c.action(RENAME, "Rename").keys("r");
        c.toggle(NIGHT, "Night", night).keys("n");
    }

    void start(gh0st::Cx &cx) override {
        cx.spawn({"echo", "from a job"}, [this](gh0st::Cx &, const gh0st::JobEvent &e) {
            if (e.kind == gh0st::JobEvent::Line) line = std::string(e.line);
        });
        cx.net_tool({"nmap", "-sn", "10.0.0.0/24"}, [this](gh0st::Cx &, const gh0st::JobEvent &e) {
            if (e.kind == gh0st::JobEvent::Line) tool = std::string(e.line);
        });
        cx.after(100, [this](gh0st::Cx &) { ticked = true; });
    }

    void ask(gh0st::Cx &cx) {
        auto d = gh0st::Dialog::text("Rename", "name").value(name).yes("rename");
        cx.ask(d, [this](gh0st::Cx &, const gh0st::Answer &a) {
            if (a.yes()) name = std::string(a.text);
        });
    }

    void key(const gh0st::Key &k, gh0st::Cx &cx) override {
        if (k.soft(5)) {
            count++;
            return;
        }
        auto a = list.key(k);
        if (!a) return;
        if (a->kind == gh0st::Action::Open && a->index == 1) ask(cx);
        if (a->index == 0) night = !night;
    }

    void command(uint32_t id, const gh0st::Step &, gh0st::Cx &cx) override {
        if (id == RENAME) ask(cx);
        if (id == NIGHT) night = !night;
    }

    void draw(gh0st::Ui &ui) const override {
        std::string n = std::to_string(count);
        ui.list(list, {
                          gh0st::Row::toggle("Night", night).icon("sun"),
                          gh0st::Row::link("Rename").value(name),
                          gh0st::Row::info("Count", n),
                          gh0st::Row::info(line, tool),
                          gh0st::Row::text(ticked ? "Ticked" : "Waiting"),
                      });
    }
};

} // namespace

int main(int argc, char **argv) { return gh0st::run(std::make_unique<Tour>(), argc, argv); }
