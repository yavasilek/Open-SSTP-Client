use super::{fields::Kind, model::Dialog, views::MENU_ID, Local, Ui, V};
use jni::{errors::Result, objects::JObject};

impl<'j> Ui<'_, 'j> {
    pub(super) fn menu(&mut self) -> Result<()> {
        let anchor = self
            .env
            .call_method(
                &self.activity,
                "findViewById",
                "(I)Landroid/view/View;",
                &[V::Int(MENU_ID)],
            )?
            .l()?;
        let popup = self.env.new_object(
            "android/widget/PopupMenu",
            "(Landroid/content/Context;Landroid/view/View;)V",
            &[V::Object(&self.activity), V::Object(&anchor)],
        )?;
        let menu = self
            .env
            .call_method(&popup, "getMenu", "()Landroid/view/Menu;", &[])?
            .l()?;
        for (index, (_, title)) in self.state.menu().iter().enumerate() {
            let title = self.string(title)?;
            self.call(
                &menu,
                "add",
                "(IIILjava/lang/CharSequence;)Landroid/view/MenuItem;",
                &[
                    V::Int(0),
                    V::Int(index as i32),
                    V::Int(index as i32),
                    V::Object(&title),
                ],
            )?;
        }
        self.env.call_method(
            &popup,
            "setOnMenuItemClickListener",
            "(Landroid/widget/PopupMenu$OnMenuItemClickListener;)V",
            &[V::Object(&self.activity)],
        )?;
        self.call(&popup, "show", "()V", &[])
    }

    fn editor(
        &mut self,
        builder: &JObject,
        kind: Kind,
        value: &str,
        hint: &str,
    ) -> Result<Local<'j>> {
        let edit = self.widget("android/widget/EditText")?;
        self.flag(&edit, "setSaveEnabled", false)?;
        self.flag(&edit, "setSingleLine", kind != Kind::Lines)?;
        // InputType textPassword, number, textMultiLine, textNoSuggestions.
        self.int(
            &edit,
            "setInputType",
            match kind {
                Kind::Secret => 0x81,
                Kind::Number => 2,
                Kind::Lines => 0x20001,
                _ => 0x80001,
            },
        )?;
        self.chars(&edit, "setText", value)?;
        self.chars(&edit, "setHint", hint)?;
        self.int(&edit, "setId", 0x5102)?;
        // A numeric KeyListener can filter input, so use the actual length.
        let len = self.env.call_method(&edit, "length", "()I", &[])?.i()?;
        self.int(&edit, "setSelection", len)?;
        let group = self.stack(true)?;
        self.pad(&group, 20, 8)?;
        self.add(&group, &edit, -1, -2)?;
        self.call(
            builder,
            "setView",
            "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;",
            &[V::Object(&group)],
        )?;
        Ok(edit)
    }

    fn choices(&mut self, builder: &JObject, d: &Dialog) -> Result<()> {
        let len = d.choices.len() as i32;
        let choices = self
            .env
            .new_object_array(len, "java/lang/CharSequence", JObject::null())?;
        for (index, label) in d.choices.iter().enumerate() {
            let text = self.string(label)?;
            self.env
                .set_object_array_element(&choices, index as i32, &text)?;
        }
        if d.multi {
            // An initial boolean array can cause recycled list rows to restore
            // the original checks. Keep the ListView as the single source of truth.
            self.call(
                builder, "setMultiChoiceItems",
                "([Ljava/lang/CharSequence;[ZLandroid/content/DialogInterface$OnMultiChoiceClickListener;)Landroid/app/AlertDialog$Builder;",
                &[V::Object(&choices), V::Object(&JObject::null()), V::Object(&JObject::null())],
            )
        } else {
            let selected = d.checked.iter().position(|on| *on).map_or(-1, |i| i as i32);
            self.call(builder,"setSingleChoiceItems","([Ljava/lang/CharSequence;ILandroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
                &[V::Object(&choices),V::Int(selected),V::Object(&JObject::null())])
        }
    }

    pub(super) fn prompt(&mut self, d: Dialog) -> Result<()> {
        let builder = self.widget("android/app/AlertDialog$Builder")?;
        for (method, label) in [("setTitle", &d.title), ("setMessage", &d.message)] {
            if !label.is_empty() {
                let text = self.string(label)?;
                self.call(
                    &builder,
                    method,
                    "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
                    &[V::Object(&text)],
                )?;
            }
        }
        let has_choices = !d.choices.is_empty();
        if has_choices {
            self.choices(&builder, &d)?;
        }
        let edit = if let Some((kind, value, hint)) = d.editor {
            self.editor(&builder, kind, &value, hint)?
        } else {
            self.env.auto_local(JObject::null())
        };
        let cancel = self.state.tr("Cancel", "Отмена");
        let (neutral, alternate) = d.alternate.unwrap_or_default();
        for (method, label) in [
            ("setNegativeButton", cancel),
            ("setPositiveButton", d.ok),
            ("setNeutralButton", neutral),
        ] {
            if label.is_empty() {
                continue;
            }
            let text = self.string(label)?;
            let null = JObject::null();
            let listener = if method == "setNegativeButton" {
                &null
            } else {
                &self.activity
            };
            let returned=self.env.call_method(&builder,method,"(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
                &[V::Object(&text),V::Object(listener)])?.l()?;
            self.env.delete_local_ref(returned)?;
        }
        let dialog = self
            .env
            .call_method(&builder, "create", "()Landroid/app/AlertDialog;", &[])?
            .l()?;
        let action = self.string(&d.action)?;
        let alternate = self.string(&alternate)?;
        self.env.call_method(&self.activity,"present","(Landroid/app/AlertDialog;Landroid/widget/EditText;Ljava/lang/String;Ljava/lang/String;Z)V",
            &[V::Object(&dialog),V::Object(&edit),V::Object(&action),V::Object(&alternate),V::Bool(has_choices.into())])?;
        if d.multi {
            let list = self
                .env
                .call_method(&dialog, "getListView", "()Landroid/widget/ListView;", &[])?
                .l()?;
            for (index, checked) in d.checked.into_iter().enumerate() {
                if checked {
                    self.call(
                        &list,
                        "setItemChecked",
                        "(IZ)V",
                        &[V::Int(index as i32), V::Bool(1)],
                    )?;
                }
            }
        }
        Ok(())
    }
}
