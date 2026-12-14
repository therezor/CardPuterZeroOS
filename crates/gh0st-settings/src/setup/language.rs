use super::Shared;
use gh0st_app::Action;
use gh0st_app::prelude::*;
use gh0st_core::{
    config::key,
    i18n::{Language, tr},
};

pub struct LanguagePage {
    answers: Shared,
    list: List,
}

impl LanguagePage {
    pub fn new(answers: Shared) -> Self {
        let mut list = List::new();
        list.select(usize::from(
            answers.borrow().language == Some(Language::SimplifiedChinese),
        ));
        Self { answers, list }
    }
}

impl Page for LanguagePage {
    fn title(&self) -> &str {
        tr("Welcome")
    }

    fn icon(&self) -> &str {
        "globe"
    }

    fn bars(&self) -> Bars {
        Bars::top().hints([("Enter", "Select")])
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        let Some(Action::Open(index)) = self.list.key(key) else {
            return;
        };
        let language = Language::ALL[index];
        let settings = cx.settings();
        settings.set_str(key::LANGUAGE, language.code());
        if settings.get_str(key::LANGUAGE) != Some(language.code()) {
            cx.toast(tr("Couldn't save language"));
            return;
        }
        self.answers.borrow_mut().language = Some(language);
        cx.done();
    }

    fn draw(&self, ui: &mut Ui) {
        ui.heading("Gh0st OS");
        ui.section(tr("Language"));
        let rows = Language::ALL.map(|language| Row::link(language.choice_name()));
        ui.list(&self.list, &rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::testing::Driver;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn the_first_page_switches_language_when_the_user_selects_chinese() {
        use crate::app::{Embed, Settings};
        use crate::model::PageId;

        let answers = Rc::new(RefCell::new(super::super::Answers::default()));
        let a = answers.clone();
        let pages = Steps::new("")
            .step(move |_| LanguagePage::new(a.clone()))
            .part("Setup")
            .step(|label| {
                Settings::embedded(Embed {
                    page: PageId::Country,
                    label: label.into(),
                    skip: true,
                    done: false,
                })
            });
        let mut driver = Driver::new(pages);
        assert_eq!(driver.title(), "Welcome");
        assert_eq!(Language::SimplifiedChinese.name(), "Simplified Chinese");
        assert_eq!(Language::SimplifiedChinese.choice_name(), "简体中文");
        driver.frame();
        driver.keys("x\nenter");
        assert_eq!(answers.borrow().language, Some(Language::SimplifiedChinese));
        assert_eq!(gh0st_core::i18n::tr("Welcome"), "欢迎");
        assert_eq!(driver.title(), "Wi-Fi 地区");
        assert_eq!(
            gh0st_core::i18n::territory_name("GB", "United Kingdom"),
            "英国"
        );
        assert_eq!(Language::English.choice_name(), "English");
        assert_eq!(Language::SimplifiedChinese.name(), "简体中文");
        assert_eq!(Language::SimplifiedChinese.choice_name(), "简体中文");
        gh0st_core::i18n::set_language(Language::English);
    }
}
