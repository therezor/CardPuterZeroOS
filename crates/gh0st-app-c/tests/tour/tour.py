"""The tour in Python: functions for the commands, the dialog, the timer
and the jobs."""

import gh0st_app as g


class Tour(g.Page):
    def __init__(self) -> None:
        self.list = g.List()
        self.night = False
        self.ticked = False
        self.count = 0
        self.name = "Ann"
        self.line = ""
        self.tool = ""

    def title(self) -> str:
        return "Tour"

    def bars(self, b: g.Bars) -> None:
        b.chip(5, "plus", "More")

    def commands(self, c: g.Commands) -> None:
        c.action(self.rename, "Rename", keys="r")
        c.toggle(self.flip, "Night", self.night, keys="n")

    def start(self, cx: g.Cx) -> None:
        cx.spawn(["echo", "from a job"], self.got)
        cx.net_tool(["nmap", "-sn", "10.0.0.0/24"], fn=self.scanned)
        cx.after(100, self.tick)

    def got(self, cx: g.Cx, e: g.JobEvent) -> None:
        if e.kind == g.JobEvent.LINE:
            self.line = e.line

    def scanned(self, cx: g.Cx, e: g.JobEvent) -> None:
        if e.kind == g.JobEvent.LINE:
            self.tool = e.line

    def tick(self, cx: g.Cx) -> None:
        self.ticked = True

    def flip(self, cx: g.Cx, step: g.Step) -> None:
        self.night = not self.night

    def rename(self, cx: g.Cx, step: g.Step) -> None:
        cx.ask(g.Dialog.text("Rename", "name", value=self.name, yes="rename"), self.renamed)

    def renamed(self, cx: g.Cx, a: g.Answer) -> None:
        if a.yes:
            self.name = a.text

    def key(self, key: g.Key, cx: g.Cx) -> None:
        if key.soft == 5:
            self.count += 1
            return
        a = self.list.key(key)
        if a is None:
            return
        if a.kind == g.Action.OPEN and a.index == 1:
            self.rename(cx, g.Step(g.Step.RUN))
        if a.index == 0:
            self.night = not self.night

    def draw(self, ui: g.Ui) -> None:
        ui.list(self.list, [
            g.Row.toggle("Night", self.night, icon="sun"),
            g.Row.link("Rename", value=self.name),
            g.Row.info("Count", str(self.count)),
            g.Row.info(self.line, self.tool),
            g.Row.text("Ticked" if self.ticked else "Waiting"),
        ])


if __name__ == "__main__":
    raise SystemExit(g.run(Tour(), app_id="tour"))
