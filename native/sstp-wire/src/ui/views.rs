//! Native Android widgets keep system text sizing, focus, accessibility and
//! touch handling. Layout sizes below are dp. TextView.setTextSize uses sp.
use super::{
    model::{Control, Row},
    Local, Ui, V,
};
use jni::{errors::Result, objects::JObject};

const FILL: i32 = -1;
const WRAP: i32 = -2;
const CENTER: i32 = 17;
const CENTER_Y: i32 = 16;
const WHITE: u32 = 0xffffff;
pub(super) const MENU_ID: i32 = 0x5101;

impl<'j> Ui<'_, 'j> {
    pub(super) fn dp(&self, value: i32) -> i32 {
        if value <= 0 {
            value
        } else {
            (value as f32 * self.state.density).round() as i32
        }
    }
    fn color(&self, light: u32, dark: u32) -> u32 {
        if self.state.dark {
            dark
        } else {
            light
        }
    }
    fn bg(&self) -> u32 {
        self.color(0xf1f5f6, 0x101819)
    }
    fn surface(&self) -> u32 {
        self.color(WHITE, 0x1b2729)
    }
    fn ink(&self) -> u32 {
        self.color(0x142c32, 0xecf7f7)
    }
    fn muted(&self) -> u32 {
        self.color(0x536971, 0xa3b9bf)
    }
    fn accent(&self) -> u32 {
        self.color(0x006b61, 0x66e0ca)
    }
    fn divider(&self) -> u32 {
        self.color(0xe5edef, 0x2b383c)
    }

    pub(super) fn widget(&mut self, class: &str) -> Result<Local<'j>> {
        let obj = self.env.new_object(
            class,
            "(Landroid/content/Context;)V",
            &[V::Object(&self.activity)],
        )?;
        Ok(self.env.auto_local(obj))
    }
    pub(super) fn int(&mut self, obj: &JObject, method: &str, n: i32) -> Result<()> {
        self.call(obj, method, "(I)V", &[V::Int(n)])
    }
    pub(super) fn flag(&mut self, obj: &JObject, method: &str, on: bool) -> Result<()> {
        self.call(obj, method, "(Z)V", &[V::Bool(on.into())])
    }
    pub(super) fn chars(&mut self, obj: &JObject, method: &str, text: &str) -> Result<()> {
        let text = self.string(text)?;
        self.call(
            obj,
            method,
            "(Ljava/lang/CharSequence;)V",
            &[V::Object(&text)],
        )
    }
    pub(super) fn pad(&mut self, obj: &JObject, x: i32, y: i32) -> Result<()> {
        let (x, y) = (V::Int(self.dp(x)), V::Int(self.dp(y)));
        self.call(obj, "setPadding", "(IIII)V", &[x, y, x, y])
    }
    pub(super) fn stack(&mut self, vertical: bool) -> Result<Local<'j>> {
        let view = self.widget("android/widget/LinearLayout")?;
        self.int(&view, "setOrientation", vertical as i32)?;
        if !vertical {
            self.int(&view, "setGravity", CENTER_Y)?;
        }
        Ok(view)
    }
    pub(super) fn add(&mut self, parent: &JObject, child: &JObject, w: i32, h: i32) -> Result<()> {
        self.call(
            parent,
            "addView",
            "(Landroid/view/View;II)V",
            &[V::Object(child), V::Int(self.dp(w)), V::Int(self.dp(h))],
        )
    }
    fn stretch(&mut self, parent: &JObject, child: &JObject, vertical: bool) -> Result<()> {
        let (w, h) = if vertical { (FILL, 0) } else { (0, WRAP) };
        let p = self.env.new_object(
            "android/widget/LinearLayout$LayoutParams",
            "(IIF)V",
            &[V::Int(w), V::Int(h), V::Float(1.)],
        )?;
        let p = self.env.auto_local(p);
        self.call(
            parent,
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[V::Object(child), V::Object(&p)],
        )
    }
    fn space(&mut self, parent: &JObject, w: i32, h: i32) -> Result<()> {
        let gap = self.widget("android/widget/Space")?;
        self.add(parent, &gap, w, h)
    }
    fn surface_color(&mut self, obj: &JObject, c: u32) -> Result<()> {
        self.int(obj, "setBackgroundColor", (c | 0xff000000) as i32)
    }
    fn round(&mut self, obj: &JObject, c: u32, r: i32) -> Result<()> {
        let d = self
            .env
            .new_object("android/graphics/drawable/GradientDrawable", "()V", &[])?;
        let d = self.env.auto_local(d);
        self.int(&d, "setColor", (c | 0xff000000) as i32)?;
        self.call(
            &d,
            "setCornerRadius",
            "(F)V",
            &[V::Float(self.dp(r) as f32)],
        )?;
        self.call(
            obj,
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[V::Object(&d)],
        )?;
        self.flag(obj, "setClipToOutline", true)
    }
    fn label(&mut self, text: &str, size: f32, color: u32, bold: bool) -> Result<Local<'j>> {
        let label = self.widget("android/widget/TextView")?;
        self.chars(&label, "setText", text)?;
        self.call(&label, "setTextSize", "(F)V", &[V::Float(size)])?;
        self.int(&label, "setTextColor", (color | 0xff000000) as i32)?;
        if bold {
            self.call(
                &label,
                "setTypeface",
                "(Landroid/graphics/Typeface;I)V",
                &[V::Object(&JObject::null()), V::Int(1)],
            )?;
        }
        Ok(label)
    }
    fn image(&mut self, index: usize, color: u32) -> Result<Local<'j>> {
        let v = self.widget("android/widget/ImageView")?;
        if let Some(id) = self.state.icons.get(index) {
            self.int(&v, "setImageResource", *id)?;
        }
        self.int(&v, "setColorFilter", (color | 0xff000000) as i32)?;
        Ok(v)
    }
    fn tag(&mut self, v: &JObject, key: &str) -> Result<()> {
        let s = self.string(key)?;
        self.call(v, "setTag", "(Ljava/lang/Object;)V", &[V::Object(&s)])
    }
    fn tint(&mut self, color: u32) -> Result<Local<'j>> {
        let tint = self
            .env
            .call_static_method(
                "android/content/res/ColorStateList",
                "valueOf",
                "(I)Landroid/content/res/ColorStateList;",
                &[V::Int(color as i32)],
            )?
            .l()?;
        Ok(self.env.auto_local(tint))
    }

    fn click(&mut self, v: &JObject, key: &str) -> Result<()> {
        self.tag(v, key)?;
        self.env.call_method(
            v,
            "setOnClickListener",
            "(Landroid/view/View$OnClickListener;)V",
            &[V::Object(&self.activity)],
        )?;
        self.flag(v, "setFocusable", true)?;
        let tint = self.tint(if key == "power" {
            0x45ffffff
        } else {
            0x24009688
        })?;
        let mask = self.env.new_object(
            "android/graphics/drawable/ColorDrawable",
            "(I)V",
            &[V::Int(-1)],
        )?;
        let mask = self.env.auto_local(mask);
        let ripple=self.env.new_object("android/graphics/drawable/RippleDrawable",
            "(Landroid/content/res/ColorStateList;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[V::Object(&tint),V::Object(&JObject::null()),V::Object(&mask)])?;
        let ripple = self.env.auto_local(ripple);
        self.call(
            v,
            "setForeground",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[V::Object(&ripple)],
        )
    }

    fn mark(&mut self, line: &JObject, key: &str, on: bool, checkbox: bool) -> Result<()> {
        let widget = self.widget(if checkbox {
            "android/widget/CheckBox"
        } else {
            "android/widget/Switch"
        })?;
        if key == "power" {
            let thumb = self.tint(if on { 0xff84ffe0 } else { 0xffffffff })?;
            let track = self.tint(if on { 0xff269888 } else { 0xff607e86 })?;
            self.call(
                &widget,
                "setThumbTintList",
                "(Landroid/content/res/ColorStateList;)V",
                &[V::Object(&thumb)],
            )?;
            self.call(
                &widget,
                "setTrackTintList",
                "(Landroid/content/res/ColorStateList;)V",
                &[V::Object(&track)],
            )?;
        }
        self.flag(&widget, "setChecked", on)?;
        self.flag(&widget, "setClickable", false)?;
        self.flag(&widget, "setFocusable", false)?;
        self.int(&widget, "setImportantForAccessibility", 2)?;
        self.tag(&widget, &format!("value:{key}"))?;
        self.add(line, &widget, WRAP, WRAP)
    }

    fn row(&mut self, parent: &JObject, row: &Row) -> Result<()> {
        let line = self.stack(false)?;
        self.pad(&line, 16, 12)?;
        self.int(&line, "setMinimumHeight", self.dp(54))?;
        let labels = self.stack(true)?;
        let warning = row.control == Control::Warning;
        let color = if warning {
            self.color(0xb2342a, 0xffb3a8)
        } else {
            self.ink()
        };
        let title = self.label(
            &row.title,
            if row.action.is_empty() { 14. } else { 16. },
            color,
            false,
        )?;
        if row.action.is_empty() {
            self.tag(&title, "HOME_STATUS")?;
            self.flag(&title, "setTextIsSelectable", true)?;
        }
        self.add(&labels, &title, FILL, WRAP)?;
        if !row.detail.is_empty() {
            self.space(&labels, 1, 2)?;
            let detail = self.label(&row.detail, 14., self.muted(), false)?;
            self.int(&detail, "setMaxLines", 3)?;
            self.add(&labels, &detail, FILL, WRAP)?;
        }
        self.stretch(&line, &labels, false)?;
        if !row.action.is_empty() {
            self.space(&line, 10, 1)?;
            if let Control::Switch(on) | Control::Check(on) = row.control {
                self.mark(
                    &line,
                    &row.action,
                    on,
                    matches!(row.control, Control::Check(_)),
                )?;
                let state = if on {
                    self.state.tr("On", "Включено")
                } else {
                    self.state.tr("Off", "Выключено")
                };
                self.chars(
                    &line,
                    "setContentDescription",
                    &format!("{}. {}. {}", row.title, row.detail, state),
                )?;
            } else {
                let arrow = self.image(4, self.muted())?;
                self.add(&line, &arrow, 18, 18)?;
            }
            if row.enabled {
                self.click(&line, &row.action)?;
            } else {
                self.tag(&line, &row.action)?;
                self.flag(&line, "setEnabled", false)?;
                self.call(&line, "setAlpha", "(F)V", &[V::Float(0.48)])?;
            }
        }
        self.add(parent, &line, FILL, WRAP)
    }

    fn banner(&mut self, content: &JObject) -> Result<()> {
        let hero = self.stack(false)?;
        self.round(
            &hero,
            if self.state.connected() {
                0x006556
            } else {
                0x143f47
            },
            22,
        )?;
        self.pad(&hero, 20, 23)?;
        let labels = self.stack(true)?;
        let title = self.label(self.state.headline(), 23., WHITE, true)?;
        let host = self.state.profile.host();
        let subtitle = if host.is_empty() {
            self.state
                .tr("Set up a server below", "Укажите сервер ниже")
                .to_owned()
        } else {
            format!("{}  ·  {}", host, self.state.profile.int("SSL_PORT"))
        };
        let desc = self.label(&subtitle, 14., 0xc2e8e6, false)?;
        self.int(&desc, "setMaxLines", 2)?;
        let badge = self.label("SSTP  /  VPN", 12., 0x8bedd9, true)?;
        self.add(&labels, &badge, FILL, WRAP)?;
        self.space(&labels, 1, 12)?;
        self.add(&labels, &title, FILL, WRAP)?;
        self.space(&labels, 1, 3)?;
        self.add(&labels, &desc, FILL, WRAP)?;
        self.stretch(&hero, &labels, false)?;
        self.space(&hero, 8, 1)?;
        self.mark(&hero, "power", self.state.active, false)?;
        let hint = if self.state.active {
            self.state.tr("Disconnect VPN", "Отключить VPN")
        } else {
            self.state.tr("Connect VPN", "Подключить VPN")
        };
        self.chars(
            &hero,
            "setContentDescription",
            &format!("{hint}. {}. {subtitle}", self.state.headline()),
        )?;
        self.click(&hero, "power")?;
        self.add(content, &hero, FILL, WRAP)
    }

    fn toolbar(&mut self, root: &JObject, apps: bool) -> Result<()> {
        let bar = self.stack(false)?;
        self.pad(&bar, 8, 5)?;
        let emblem = self.image(if apps { 6 } else { 0 }, self.accent())?;
        self.pad(&emblem, 10, 10)?;
        if apps {
            self.chars(
                &emblem,
                "setContentDescription",
                self.state.tr("Back", "Назад"),
            )?;
            self.click(&emblem, "back")?;
        }
        self.add(&bar, &emblem, 48, 48)?;
        let text = if apps {
            self.state.tr("Apps", "Приложения")
        } else {
            "Open SSTP"
        };
        let title = self.label(text, 21., self.ink(), true)?;
        self.stretch(&bar, &title, false)?;
        let more = self.image(5, self.ink())?;
        self.pad(&more, 12, 12)?;
        self.int(&more, "setId", MENU_ID)?;
        self.chars(
            &more,
            "setContentDescription",
            self.state.tr("More options", "Меню"),
        )?;
        self.click(&more, "menu")?;
        self.add(&bar, &more, 48, 48)?;
        self.add(root, &bar, FILL, WRAP)
    }

    fn navigation(&mut self, root: &JObject, route: &str) -> Result<()> {
        let nav = self.stack(false)?;
        self.surface_color(&nav, self.surface())?;
        self.pad(&nav, 8, 6)?;
        for (idx, (name, title)) in self.state.tabs().into_iter().enumerate() {
            let on = name == route || (name == "settings" && route.starts_with("apps:"));
            let c = if on { self.accent() } else { self.muted() };
            let tile = self.stack(true)?;
            self.int(&tile, "setGravity", CENTER)?;
            self.pad(&tile, 3, 5)?;
            let glyph = self.image(idx + 1, c)?;
            if on {
                self.round(&tile, self.color(0xd7f2ec, 0x19433f), 16)?;
            }
            self.add(&tile, &glyph, 23, 23)?;
            self.space(&tile, 1, 2)?;
            let label = self.label(title, 12., c, on)?;
            self.int(&label, "setGravity", CENTER)?;
            self.add(&tile, &label, FILL, WRAP)?;
            self.flag(&tile, "setSelected", on)?;
            self.click(&tile, name)?;
            self.stretch(&nav, &tile, false)?;
        }
        self.add(root, &nav, FILL, WRAP)
    }

    pub(super) fn draw(&mut self, route: &str) -> Result<()> {
        let root = self.stack(true)?;
        self.surface_color(&root, self.bg())?;
        self.toolbar(&root, route.starts_with("apps:"))?;
        let scroll = self.widget("android/widget/ScrollView")?;
        let content = self.stack(true)?;
        self.pad(&content, 16, 10)?;
        if route == "home" {
            self.banner(&content)?;
        }
        for (i, card) in self.state.cards(route).iter().enumerate() {
            if i > 0 || route == "home" {
                self.space(&content, 1, 18)?;
            }
            if !card.0.is_empty() {
                let label = self.label(card.0, 14., self.accent(), true)?;
                self.pad(&label, 5, 0)?;
                self.add(&content, &label, FILL, WRAP)?;
                self.space(&content, 1, 7)?;
            }
            let group = self.stack(true)?;
            self.round(&group, self.surface(), 18)?;
            for (index, row) in card.1.iter().enumerate() {
                if index > 0 {
                    let line = self.widget("android/view/View")?;
                    self.surface_color(&line, self.divider())?;
                    self.add(&group, &line, FILL, 1)?;
                }
                self.row(&group, row)?;
            }
            self.add(&content, &group, FILL, WRAP)?;
        }
        self.space(&content, 1, 12)?;
        self.add(&scroll, &content, FILL, WRAP)?;
        self.stretch(&root, &scroll, true)?;
        self.navigation(&root, route)?;
        let page = self.string(route)?;
        self.env.call_method(
            &self.activity,
            "install",
            "(Landroid/view/View;Landroid/widget/ScrollView;Ljava/lang/String;)V",
            &[V::Object(&root), V::Object(&scroll), V::Object(&page)],
        )?;
        Ok(())
    }
}
