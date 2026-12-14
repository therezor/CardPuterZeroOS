use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

struct Input(Rc<RefCell<String>>);

impl Page for Input {
    fn title(&self) -> &str {
        "Input"
    }
    fn bars(&self) -> Bars {
        Bars::top()
    }
    fn draw(&self, _: &mut Ui) {}
    fn typing(&self) -> bool {
        true
    }
    fn pinyin_input(&self) -> bool {
        true
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        match key {
            Key::Char(c) => self.0.borrow_mut().push(c),
            Key::Ctrl('p') => cx.ask(1, Dialog::password("Password")),
            Key::Ctrl('d') => cx
                .settings()
                .set_str(gh0st_core::config::key::PINYIN_SCHEME, "flypy"),
            Key::Ctrl('b') => {
                use gh0st_core::input_methods::InputMethod;
                let method = InputMethod::ChinesePinyin;
                let enabled = method.enabled(cx.settings().config());
                cx.settings().set_bool(method.config_key(), !enabled);
            }
            _ => {}
        }
    }

    fn answer(&mut self, _: u32, answer: Answer, _: &mut Cx) {
        if let Answer::Yes(text) = answer {
            self.0.borrow_mut().push_str(&text);
        }
    }
}

#[test]
fn pinyin_switch_select_cancel_and_password_passthrough() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ime/pinyin.tsv");
    // This integration binary contains only this test.
    unsafe { std::env::set_var("GH0ST_PINYIN_DICT", path) };
    let text = Rc::new(RefCell::new(String::new()));
    let mut driver = Driver::new(Input(text.clone()));
    let bar_pixels = |driver: &mut Driver| {
        let frame = driver.frame();
        let height = gh0st_ui::theme::CARDPUTER.bar_h;
        frame.pixels()[..(frame.width() * height) as usize].to_vec()
    };
    let direct_bar = bar_pixels(&mut driver);
    driver.keys("ctrl+space");
    let pinyin_bar = bar_pixels(&mut driver);
    assert!(pinyin_bar != direct_bar);
    driver.keys("type nihao\nspace\ntype zhongguo\n1");
    assert_eq!(&*text.borrow(), "你好中国");
    assert!(bar_pixels(&mut driver) == pinyin_bar);
    driver.keys("type ni\nesc\nctrl+p");
    let password_bar = bar_pixels(&mut driver);
    assert!(password_bar != pinyin_bar && password_bar != direct_bar);
    driver.keys("ctrl+space");
    assert!(bar_pixels(&mut driver) == password_bar);
    driver.keys("type nihao\nenter");
    assert_eq!(&*text.borrow(), "你好中国nihao");
    assert!(bar_pixels(&mut driver) == pinyin_bar);
    driver.keys("ctrl+space");
    assert!(bar_pixels(&mut driver) == direct_bar);
    driver.keys("type ok");
    assert_eq!(&*text.borrow(), "你好中国nihaook");

    text.borrow_mut().clear();
    driver.keys("ctrl+space\ntype nh\nspace\ntype wm\n1\ntype nhm\nspace");
    assert_eq!(&*text.borrow(), "你好我们你好吗");
    driver.keys("type an\nspace");
    assert_eq!(&*text.borrow(), "你好我们你好吗按");

    text.borrow_mut().clear();
    driver.keys("type zho\n1\ntype niha\nspace\ntype zhongg\n1");
    assert_eq!(&*text.borrow(), "中你好中国");
    driver.keys("type zhon\nbackspace\n3");
    assert_eq!(&*text.borrow(), "中你好中国种");
    driver.keys("type zho\nright\n1");
    assert_eq!(&*text.borrow(), "中你好中国种仲");
    driver.keys("type zzzzz\nenter");
    assert_eq!(&*text.borrow(), "中你好中国种仲zzzzz");
    driver.keys("ctrl+space");

    driver.keys("ctrl+d\nctrl+space");
    let double_bar = bar_pixels(&mut driver);
    assert_ne!(double_bar, pinyin_bar);
    assert_ne!(double_bar, direct_bar);
    text.borrow_mut().clear();
    driver.keys("type ni'hc\nspace\ntype vsgo\n1");
    assert_eq!(&*text.borrow(), "你好中国");
    driver.keys("type a\nesc\ntype a\nspace");
    assert_eq!(&*text.borrow(), "你好中国a");
    driver.keys("type aa\nspace");
    assert_eq!(&*text.borrow(), "你好中国a啊");
    driver.keys("type lo\nbackspace\nesc\nctrl+p\ntype vsgo\nenter");
    assert_eq!(&*text.borrow(), "你好中国a啊vsgo");
    assert_eq!(bar_pixels(&mut driver), double_bar);

    let home = std::env::temp_dir().join(format!("gh0st-pinyin-test-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut driver = Driver::in_home(Input(text.clone()), &home);
    text.borrow_mut().clear();
    driver.keys("ctrl+space\ntype woxiangqubeijing\n1");
    assert_eq!(&*text.borrow(), "我想去北京");
    driver.keys("type womenjintianhenkaixin\n1");
    assert_eq!(&*text.borrow(), "我想去北京我们今天很开心");

    driver.keys("type zhong\n2");
    assert!(text.borrow().ends_with('种'));
    drop(driver);
    let mut reopened = Driver::in_home(Input(text.clone()), &home);
    reopened.keys("ctrl+space\ntype zhong\n1");
    assert!(text.borrow().ends_with("种种"));
    gh0st_app::clear_pinyin_history(&home).unwrap();
    reopened.keys("ctrl+space\nctrl+space\ntype zhong\n1");
    assert!(text.borrow().ends_with("种种中"));

    std::fs::remove_dir_all(home).unwrap();

    let mut switching = Driver::new(Input(text.clone()));
    text.borrow_mut().clear();
    switching.keys("ctrl+space\ntype ni\nctrl+b\nctrl+space\ntype nihao");
    assert_eq!(&*text.borrow(), "nihao");
    switching.keys("ctrl+b\nctrl+space\ntype nihao\n1");
    assert_eq!(&*text.borrow(), "nihao你好");

    text.borrow_mut().clear();
    switching.keys("type nihoa\n1");
    assert_eq!(&*text.borrow(), "你好");
    switching.keys("type beijing\n1\nctrl+tab\n2");
    assert_eq!(&*text.borrow(), "你好北京大学");
    switching.keys("type womenmingtianqubeijingdaxuecanguanwanshangyiqichifan\n1");
    assert_eq!(
        &*text.borrow(),
        "你好北京大学我们明天去北京大学参观晚上一起吃饭"
    );
    text.borrow_mut().clear();
    switching.keys("ctrl+space\nctrl+space\ntype nhsrkl\n1");
    assert_eq!(&*text.borrow(), "你好生日快乐");
}
