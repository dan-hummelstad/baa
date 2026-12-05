//! Settings › Mail: the switch, the accounts and the form that adds one (`mail/setup.rs`).

use baa_mail::{provider::Provider, Account, AccountId, Error, SignIn};
use baa_model::{RemoteImages, Settings};
use baa_web::{MenuItem, WebHost};
use gpui::{div, prelude::*, px, AnyElement, ClipboardItem, Context, MouseButton, SharedString};

use super::{Field, Item, SettingsView};
use crate::{
    browser::drop_in,
    controls::spinner,
    input::Menus,
    mail::setup::MailField,
    motion::Feel,
    theme::{ascii, fade, r, surface},
};

pub(crate) fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::ICloud => "iCloud",
        Provider::Gmail => "Gmail",
        Provider::Fastmail => "Fastmail",
        Provider::Yahoo => "Yahoo",
        Provider::Other => "Other IMAP",
    }
}

fn categories_detail(status: baa_mail::ModelStatus) -> &'static str {
    use baa_mail::ModelStatus::*;
    match status {
        Available => "Primary, Social and Promotions. Bulk mail is sorted by Apple's on-device model; no mail leaves this Mac.",
        NotEligible => "Primary, Social and Promotions. This Mac cannot run Apple Intelligence, so most bulk mail stays in Primary.",
        AppleIntelligenceOff => "Primary, Social and Promotions. Turn on Apple Intelligence in System Settings to sort bulk mail; until then most of it stays in Primary.",
        NotReady => "Primary, Social and Promotions. Apple Intelligence is still downloading; until it is ready, most bulk mail stays in Primary.",
        Unavailable => "Primary, Social and Promotions. Apple's on-device model needs macOS 26 or later; without it, most bulk mail stays in Primary.",
    }
}

/// The mail actions of the Keyboard tab, under their own heading.
pub(super) fn shortcuts() -> Vec<(&'static str, Box<dyn gpui::Action>)> {
    use crate::actions::*;
    vec![
        ("New Message", Box::new(NewMessage)),
        ("Reply", Box::new(Reply)),
        ("Reply All", Box::new(ReplyAll)),
        ("Forward Message", Box::new(ForwardMessage)),
        ("Send", Box::new(SendMessage)),
        ("Delete Message", Box::new(DeleteMessage)),
        ("Search Mail", Box::new(SearchMail)),
        ("Back to the List", Box::new(BackToList)),
        ("Browser ⇄ Mail", Box::new(ToggleMail)),
    ]
}

impl<H: WebHost> SettingsView<H> {
    pub(super) fn mail_tab(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let (private, running) = {
            let b = self.browser.read(cx);
            (b.private, b.mail.is_some())
        };
        let detail = match (running, private, s.mail.enabled) {
            (true, ..) => "",
            (_, true, _) => "Mail is not available in a private window.",
            (_, _, true) => "Mail is not running in this window.",
            _ => "Turn on Mail to add an account.",
        };
        let add = running.then(|| {
            let label = if self.mail_setup.open { "Cancel" } else { "Add an account…" };
            self.button_with("mail-add", label, false, !self.mail_setup.busy, cx).on_click(cx.listener(|this, _, _, cx| this.mail_toggle_form(cx))).into_any_element()
        });
        let mut out = vec![
            self.row(
                "mail_enabled",
                "Off by default. No data leaves this Mac except to your own mail servers.",
                self.toggle("pref-mail", s.mail.enabled, |s, v| s.mail.enabled = v, cx),
            ),
            self.row(
                "mail_codes",
                "Offers a code from a message to the page waiting for one, from the accounts switched on below.",
                self.toggle("pref-mail-codes", s.mail.codes, |s, v| s.mail.codes = v, cx),
            ),
            self.row(
                "mail_categories",
                categories_detail(baa_mail::model_status()),
                self.toggle("pref-mail-categories", s.mail.categories, |s, v| s.mail.categories = v, cx),
            ),
            self.row("mail_accounts", detail, add.unwrap_or_else(|| div().into_any_element())),
        ];
        if running {
            out.extend(self.mail_accounts(s.mail.codes, cx));
            if self.mail_setup.open {
                out.extend(self.mail_form(cx));
            }
        }
        out.push(self.row(
            "mail_images",
            "Loading one tells the sender the message was opened.",
            self.segments(
                "pref-mail-images",
                vec![
                    (RemoteImages::Ask, "Ask for each message".into()),
                    (RemoteImages::Always, "Always load".into()),
                    (RemoteImages::Never, "Never load".into()),
                ],
                s.mail.remote_images,
                |v, s| s.mail.remote_images = v,
                cx,
            ),
        ));
        out
    }

    /// The accounts of each stored Space, then those of every Space once.
    fn mail_accounts(&self, codes: bool, cx: &mut Context<Self>) -> Vec<Item> {
        let groups: Vec<(SharedString, Vec<Account>)> = {
            let b = self.browser.read(cx);
            let mut shared: Vec<Account> = Vec::new();
            let mut groups = Vec::new();
            for space in b.session.spaces().iter().filter(|s| !s.ephemeral) {
                let Some((mail, mail_space)) = b.mail_of(space.id) else { continue };
                let (own, every): (Vec<_>, Vec<_>) = mail.accounts(mail_space).into_iter().partition(|a| a.space.is_some());
                for account in every {
                    if !shared.iter().any(|a| a.id == account.id) {
                        shared.push(account);
                    }
                }
                groups.push((SharedString::from(format!("{} {}", space.icon, space.name)), own));
            }
            groups.push(("Every Space".into(), shared));
            groups
        };
        let mut out = Vec::new();
        if groups.iter().all(|(_, accounts)| accounts.is_empty()) {
            out.push(self.note("No accounts yet."));
        }
        for (title, accounts) in groups.into_iter().filter(|(_, a)| !a.is_empty()) {
            out.push((None, div().pt(px(10.)).px(px(26.)).text_size(px(11.)).text_color(surface::muted()).child(title).into_any_element()));
            out.extend(accounts.iter().map(|a| self.mail_account_row(a, codes, cx)));
        }
        out
    }

    /// `codes`: the global switch; off, the account's own is greyed.
    fn mail_account_row(&self, account: &Account, codes: bool, cx: &mut Context<Self>) -> Item {
        let id = account.id;
        let confirming = self.mail_setup.confirm_remove == Some(id);
        let sign_in = !confirming && self.mail_needs_sign_in(id, cx);
        let detail = if confirming {
            format!("Remove {}? Its mail here and its sign-in go; the mail stays on the server.", account.address)
        } else if sign_in {
            format!("{} · Sign in again", account.address)
        } else {
            format!("{} · {}", account.address, provider_name(account.provider))
        };
        let tone = if sign_in { surface::warn() } else { surface::muted() };
        let detail = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(11.5))
            .text_color(tone)
            .when(sign_in && !ascii(), |d| d.child(crate::icons::icon("triangle-alert", 12., tone.into())))
            .child(SharedString::from(detail));
        let buttons = if confirming {
            let pair = div()
                .flex()
                .gap(px(6.))
                .child(self.button("mail-remove-cancel", "Cancel", false, cx).on_click(cx.listener(|this, _, _, cx| this.mail_ask_remove(None, cx))))
                .child(self.button("mail-remove-yes", "Remove", true, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_remove(id, cx))));
            drop_in(pair, ("mail-remove-confirm", id.0)).into_any_element()
        } else {
            let sign_in = sign_in.then(|| self.button("mail-account-sign-in", "Sign in again…", false, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_sign_in_again(id, cx))));
            let remove = self.button("mail-remove", "Remove", false, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_ask_remove(Some(id), cx)));
            div().flex().gap(px(6.)).children(sign_in).child(remove).into_any_element()
        };
        let key = ("mail-account", id.0);
        let lit = if self.mail_setup.menu_for == Some(id) { 1. } else { self.motion.get(key, Feel::Hover) };
        let (address, account_codes) = (account.address.clone(), account.codes);
        let el = div()
            .id(key)
            .debug_selector(move || format!("mail-account:{}", id.0))
            .rounded(r(8.))
            .when(!ascii(), |d| d.bg(fade(surface::key().into(), lit)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.mail_account_menu(id, &address, account_codes, codes, e.position, window, cx);
                }),
            )
            .py(px(5.))
            .pl(px(26.))
            .pr(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_size(px(12.5)).child(SharedString::from(account.name.clone())))
                    .child(detail),
            )
            .child(self.mail_codes_switch(account, codes, cx))
            .child(div().flex_none().child(buttons));
        (None, self.feel(el, key, cx).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn mail_account_menu(&mut self, id: AccountId, address: &str, on: bool, enabled: bool, at: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(Menus(show)) = cx.try_global::<Menus>().cloned() else { return };
        self.mail_setup.menu_for = Some(id);
        cx.notify();
        let mut items = vec![MenuItem::action("Copy Address", 0), MenuItem::Action { label: "Verification Codes".into(), enabled, checked: on, id: 1 }, MenuItem::Separator];
        if self.mail_needs_sign_in(id, cx) {
            items.push(MenuItem::action("Sign In Again…", 3));
        }
        items.push(MenuItem::action("Remove Account…", 2));
        let (this, address) = (cx.entity().downgrade(), address.to_owned());
        show(at, items, window, cx, Box::new(move |picked, _, cx| {
            this.update(cx, |this, cx| {
                this.mail_setup.menu_for = None;
                match picked {
                    Some(0) => cx.write_to_clipboard(ClipboardItem::new_string(address)),
                    Some(1) => this.mail_set_codes(id, !on, cx),
                    Some(2) => this.mail_ask_remove(Some(id), cx),
                    Some(3) => this.mail_sign_in_again(id, cx),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn mail_codes_switch(&self, account: &Account, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let (id, on) = (account.id, account.codes);
        let el = div()
            .id(("mail-account-codes", id.0))
            .debug_selector(move || format!("mail-account-codes:{}:{}", id.0, if on { "on" } else { "off" }))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.5))
            .text_color(surface::muted())
            .child("Codes")
            .child(self.switch("mail-account-codes", on));
        if !enabled {
            return el.opacity(0.4).into_any_element();
        }
        el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.mail_set_codes(id, !on, cx))).into_any_element()
    }

    fn form_row(&self, selector: &'static str, label: &'static str, control: AnyElement) -> Item {
        let control = div().when(self.mail_setup.busy, |d| d.opacity(0.5).capture_any_mouse_down(|_, _, cx| cx.stop_propagation())).child(control).into_any_element();
        self.sub_row(selector.into(), SharedString::from(label).into_any_element(), control)
    }

    fn mail_form(&self, cx: &mut Context<Self>) -> Vec<Item> {
        let space_name = {
            let b = self.browser.read(cx);
            b.mail_space().and_then(|(_, space)| b.session.space(space.id())).map(|s| s.name.clone())
        };
        let Some(space_name) = space_name else {
            return vec![self.note("Mail is not available in an incognito Space. Switch to another Space to add an account.")];
        };
        let setup = &self.mail_setup;
        let provider = setup.provider;
        let providers = [Provider::ICloud, Provider::Gmail, Provider::Fastmail, Provider::Yahoo, Provider::Other];
        let mut out = if let Some((account, _)) = &setup.again {
            let fixed = format!("{} · {}", account.address, provider_name(provider));
            vec![self.form_row("mail-form:account", "Sign in again", div().text_size(px(12.5)).child(fixed).into_any_element())]
        } else {
            vec![
                self.form_row(
                    "mail-form:provider",
                    "Provider",
                    self.segments_with("mail-provider", providers.map(|p| (p, provider_name(p).into())).to_vec(), provider, |this, p, cx| this.mail_pick_provider(p, cx), cx),
                ),
                self.form_row(
                    "mail-form:where",
                    "Where",
                    self.segments_with(
                        "mail-where",
                        vec![(false, format!("This Space ({space_name})").into()), (true, "Every Space".into())],
                        setup.every_space,
                        |this, every, cx| this.mail_set_every_space(every, cx),
                        cx,
                    ),
                ),
                self.form_row("mail-form:name", "Name", self.field(Field::Mail(MailField::Name), "mail-name", "Your name", 260., cx)),
                self.form_row("mail-form:address", "Address", self.field(Field::Mail(MailField::Address), "mail-address", "you@example.com", 260., cx)),
            ]
        };
        let busy = setup.busy;
        let again = setup.again.is_some();
        let go = match provider.sign_in() {
            SignIn::Password => {
                out.push(self.form_row("mail-form:password", "App password", self.field(Field::Mail(MailField::Password), "mail-password", "App password", 260., cx)));
                if provider == Provider::Other {
                    out.push(self.form_row("mail-form:imap", "IMAP server", self.server_fields((Field::Mail(MailField::ImapHost), Field::Mail(MailField::ImapPort)), ("mail-imap-host", "mail-imap-port"), "imap.example.com", cx)));
                    out.push(self.form_row("mail-form:smtp", "SMTP server", self.server_fields((Field::Mail(MailField::SmtpHost), Field::Mail(MailField::SmtpPort)), ("mail-smtp-host", "mail-smtp-port"), "smtp.example.com", cx)));
                    out.push(self.note("baa connects only on the standard ports: 993 or 143 for IMAP, 465 or 587 for SMTP."));
                }
                (if busy { "Checking sign-in…" } else if again { "Sign in again" } else { "Add account" }, "mail-add-account", true)
            }
            SignIn::Google => match &setup.google {
                Some(Err(Error::NotSetUp)) => ("Google sign-in is not set up in this build yet", "mail-google", false),
                Some(Err(_)) => ("Sign in with Google", "mail-google", false),
                _ => (if busy { "Waiting for Google…" } else { "Sign in with Google" }, "mail-google", true),
            },
        };
        let (label, id, enabled) = go;
        let button = self
            .button_with(id, "", enabled, enabled && !busy, cx)
            .when(busy, |b| b.child(div().mr(px(6.)).child(spinner(12., gpui::white()))))
            .child(SharedString::from(label))
            .on_click(cx.listener(|this, _, _, cx| this.mail_add_account(cx)));
        let mut col = div().flex().flex_col().gap(px(6.)).child(div().flex().child(button));
        if let Some(error) = setup.error.clone().or_else(|| match &setup.google {
            Some(Err(e)) if *e != Error::NotSetUp => Some(e.to_string()),
            _ => None,
        }) {
            col = col.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(surface::warn())
                    .child(div().flex_none().mt(px(1.)).child(crate::icons::icon("triangle-alert", 14., surface::warn().into())))
                    .child(div().debug_selector(|| "mail-error".into()).flex_1().min_w_0().child(SharedString::from(error))),
            );
        }
        out.push((None, div().py(px(6.)).pl(px(26.)).child(col).into_any_element()));
        out.into_iter()
            .enumerate()
            .map(|(i, (id, el))| (id, drop_in(div().flex_none().child(el), ("mail-form-in", i as u64)).into_any_element()))
            .collect()
    }

    fn server_fields(&self, fields: (Field, Field), ids: (&'static str, &'static str), placeholder: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let ((host, port), (host_id, port_id)) = (fields, ids);
        div()
            .flex()
            .gap(px(6.))
            .child(self.field(host, host_id, placeholder, 190., cx))
            .child(self.field(port, port_id, "Port", 56., cx))
            .into_any_element()
    }
}
