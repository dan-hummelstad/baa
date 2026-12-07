//! Settings › Mail: the switch, the list of accounts, a page per account, and the Add Account
//! page (its state and steps are `mail/setup.rs`).

use baa_mail::{provider::Provider, Account, AccountId, Error, SignIn};
use baa_model::{RemoteImages, Settings};
use baa_web::{MenuItem, WebHost};
use gpui::{div, prelude::*, px, AnyElement, App, ClipboardItem, Context, MouseButton, SharedString};

use super::{
    controls::{avatar, labeled},
    panel, Field, Item, Page, SettingsView, BARE,
};
use crate::{
    browser::{drop_in, shadow},
    controls::spinner,
    input::Menus,
    mail::setup::MailField,
    motion::Feel,
    theme::{ascii, fade, mix, r, surface},
};

const PROVIDERS: [Provider; 5] = [Provider::ICloud, Provider::Gmail, Provider::Fastmail, Provider::Yahoo, Provider::Other];

pub(crate) fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::ICloud => "iCloud",
        Provider::Gmail => "Gmail",
        Provider::Fastmail => "Fastmail",
        Provider::Yahoo => "Yahoo",
        Provider::Other => "Other IMAP",
    }
}

fn provider_colour(provider: Provider) -> u32 {
    match provider {
        Provider::ICloud => 0x3693F3,
        Provider::Gmail => 0xEA4335,
        Provider::Fastmail => 0x0067B9,
        Provider::Yahoo => 0x6001D2,
        Provider::Other => 0x6B7280,
    }
}

fn provider_badge(provider: Provider, size: f32) -> AnyElement {
    let icon = (provider == Provider::Other).then_some("server");
    avatar(provider_name(provider), icon, provider_colour(provider), size)
}

fn provider_hint(provider: Provider) -> &'static str {
    match provider {
        Provider::ICloud => "iCloud Mail takes an app-specific password, made at account.apple.com under Sign-In and Security.",
        Provider::Gmail => "You sign in on Google's own page, in a new tab. baa never sees your password.",
        Provider::Fastmail => "Fastmail takes an app password, made in its settings under Privacy & Security.",
        Provider::Yahoo => "Yahoo takes an app password, made under Account Security in your Yahoo account.",
        Provider::Other => "baa connects only on the standard ports: 993 or 143 for IMAP, 465 or 587 for SMTP.",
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
    /// Every account once, with where it is: its Space, or every Space.
    fn mail_accounts_all(&self, cx: &App) -> Vec<(Account, String)> {
        let b = self.browser.read(cx);
        let mut out: Vec<(Account, String)> = Vec::new();
        for space in b.session.spaces().iter().filter(|s| !s.ephemeral) {
            let Some((mail, mail_space)) = b.mail_of(space.id) else { continue };
            for account in mail.accounts(mail_space) {
                if out.iter().any(|(a, _)| a.id == account.id) {
                    continue;
                }
                let place = if account.space.is_some() { format!("{} {}", space.icon, space.name) } else { "Every Space".into() };
                out.push((account, place));
            }
        }
        out
    }

    pub(super) fn mail_account_by_id(&self, id: AccountId, cx: &App) -> Option<Account> {
        self.mail_accounts_all(cx).into_iter().map(|(a, _)| a).find(|a| a.id == id)
    }

    pub(super) fn mail_tab(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let (private, running) = {
            let b = self.browser.read(cx);
            (b.private, b.mail.is_some())
        };
        let accounts = if running { self.mail_accounts_all(cx) } else { Vec::new() };
        let detail = match (running, private, s.mail.enabled) {
            (true, ..) if accounts.is_empty() => "None yet. iCloud, Gmail, Fastmail, Yahoo or any IMAP account.",
            (true, ..) => "Click one for its settings; right-click for more.",
            (_, true, _) => "Mail is not available in a private window.",
            (_, _, true) => "Mail is not running in this window.",
            _ => "Turn on Mail to add an account.",
        };
        let add = running.then(|| {
            self.button_with("mail-add", "Add Account…", true, !self.mail_setup.busy, cx).on_click(cx.listener(|this, _, _, cx| this.mail_open_form(cx))).into_any_element()
        });
        let mut out = vec![
            self.row(
                "mail_enabled",
                "Off by default. No data leaves this Mac except to your own mail servers.",
                self.toggle("pref-mail", s.mail.enabled, |s, v| s.mail.enabled = v, cx),
            ),
            self.section("Accounts"),
            self.row("mail_accounts", detail, add.unwrap_or_else(|| div().into_any_element())),
        ];
        out.extend(accounts.iter().map(|(a, place)| self.mail_account_row(a, place, cx)));
        out.extend([
            self.section("Reading"),
            self.row(
                "mail_categories",
                categories_detail(baa_mail::model_status()),
                self.toggle("pref-mail-categories", s.mail.categories, |s, v| s.mail.categories = v, cx),
            ),
            self.row(
                "mail_images",
                "Loading one tells the sender the message was opened.",
                self.segments(
                    "pref-mail-images",
                    vec![(RemoteImages::Ask, "Ask".into()), (RemoteImages::Always, "Always".into()), (RemoteImages::Never, "Never".into())],
                    s.mail.remote_images,
                    |v, s| s.mail.remote_images = v,
                    cx,
                ),
            ),
            self.section("Verification codes"),
            self.row(
                "mail_codes",
                "Offers a code from a message to the page waiting for one, from the accounts that allow it.",
                self.toggle("pref-mail-codes", s.mail.codes, |s, v| s.mail.codes = v, cx),
            ),
        ]);
        out
    }

    fn mail_account_row(&self, account: &Account, place: &str, cx: &mut Context<Self>) -> Item {
        let id = account.id;
        let sign_in = self.mail_needs_sign_in(id, cx);
        let detail: AnyElement = if sign_in {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(surface::warn())
                .when(!ascii(), |d| d.child(crate::icons::icon("triangle-alert", 12., surface::warn().into())))
                .child(SharedString::from(format!("{} · Sign in again", account.address)))
                .into_any_element()
        } else {
            SharedString::from(format!("{} · {} · {place}", account.address, provider_name(account.provider))).into_any_element()
        };
        let button = sign_in.then(|| {
            self.button("mail-account-sign-in", "Sign In Again…", true, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.mail_sign_in_again(id, cx);
                }))
                .into_any_element()
        });
        let menu_open = self.mail_setup.menu_for == Some(id);
        let (address, codes, all_codes) = (account.address.clone(), account.codes, self.browser.read(cx).settings.mail.codes);
        let el = self
            .link_row(
                format!("mail-account:{}", id.0),
                Some(avatar(&account.name, None, provider_colour(account.provider), 34.)),
                labeled(account.name.clone(), Some(detail)),
                button,
                move |this, cx| this.open_page(Page::Account(id), cx),
                cx,
            )
            .when(menu_open, |d| d.bg(fade(surface::key().into(), 0.6)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.mail_account_menu(id, &address, codes, all_codes, e.position, window, cx);
                }),
            );
        (None, el.into_any_element())
    }

    pub(super) fn mail_account_page(&self, id: AccountId, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let Some((account, place)) = self.mail_accounts_all(cx).into_iter().find(|(a, _)| a.id == id) else { return Vec::new() };
        let sign_in = self.mail_needs_sign_in(id, cx);
        let chip = |text: SharedString| div().px(px(8.)).py(px(2.)).rounded(r(10.)).bg(surface::key()).text_size(px(11.5)).text_color(surface::muted()).child(text);
        let hero = div()
            .py(px(16.))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(avatar(&account.name, None, provider_colour(account.provider), 48.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().truncate().text_size(px(16.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(account.name.clone())))
                    .child(div().flex().gap(px(6.)).child(chip(provider_name(account.provider).into())).child(chip(place.into()))),
            )
            .children(sign_in.then(|| {
                self.button("mail-account-sign-in", "Sign In Again…", true, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_sign_in_again(id, cx)))
            }));
        let mut out = vec![(None, hero.into_any_element())];
        if sign_in {
            out.push(self.sub_row(
                "mail-account-warning".into(),
                div().whitespace_normal().text_color(surface::warn()).child("The server refused the saved sign-in. Mail stops coming until you sign in again.").into_any_element(),
                div().into_any_element(),
            ));
        }
        let codes_detail = if s.mail.codes { "Offers codes from this account's mail to the page waiting for one." } else { "Off for every account under Mail › Verification codes." };
        out.push(self.section("Settings"));
        out.push(self.sub_row("mail-account-field:codes".into(), labeled("Verification codes", Some(SharedString::from(codes_detail).into_any_element())), self.mail_codes_switch(&account, s.mail.codes, cx)));
        out.push(self.section("Servers"));
        let server = |s: &baa_mail::Server| SharedString::from(format!("{}:{}", s.host, s.port)).into_any_element();
        let how = match account.sign_in {
            SignIn::Google => "Google",
            SignIn::Password => "App password",
        };
        out.push(self.sub_row("mail-account-field:imap".into(), labeled("Incoming (IMAP)", None), server(&account.servers.imap)));
        out.push(self.sub_row("mail-account-field:smtp".into(), labeled("Outgoing (SMTP)", None), server(&account.servers.smtp)));
        out.push(self.sub_row("mail-account-field:login".into(), labeled("Signs in as", None), SharedString::from(format!("{} · {how}", account.servers.login)).into_any_element()));
        out.push(self.section("Remove"));
        let confirming = self.mail_setup.confirm_remove == Some(id);
        let buttons = if confirming {
            let pair = div()
                .flex()
                .gap(px(6.))
                .child(self.button("mail-remove-cancel", "Cancel", false, cx).on_click(cx.listener(|this, _, _, cx| this.mail_ask_remove(None, cx))))
                .child(self.button("mail-remove-yes", "Remove", true, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_remove(id, cx))));
            drop_in(pair, ("mail-remove-confirm", id.0)).into_any_element()
        } else {
            self.button("mail-remove", "Remove Account…", false, cx).on_click(cx.listener(move |this, _, _, cx| this.mail_ask_remove(Some(id), cx))).into_any_element()
        };
        let detail = if confirming { "Its mail here and its sign-in go; the mail stays on the server." } else { "Removes it from baa only." };
        out.push(self.sub_row("mail-account-field:remove".into(), labeled("Remove this account", Some(SharedString::from(detail).into_any_element())), buttons));
        out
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
                    Some(2) => {
                        this.open_page(Page::Account(id), cx);
                        this.mail_ask_remove(Some(id), cx);
                    }
                    Some(3) => this.mail_sign_in_again(id, cx),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// `enabled`: the global switch; off, the account's own is greyed.
    fn mail_codes_switch(&self, account: &Account, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let (id, on) = (account.id, account.codes);
        let el = div()
            .id(("mail-account-codes", id.0))
            .debug_selector(move || format!("mail-account-codes:{}:{}", id.0, if on { "on" } else { "off" }))
            .flex_none()
            .child(self.switch("mail-account-codes", on));
        if !enabled {
            return el.opacity(0.4).into_any_element();
        }
        el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.mail_set_codes(id, !on, cx))).into_any_element()
    }

    fn form_row(&self, selector: &'static str, label: &'static str, control: AnyElement) -> Item {
        let control = div().when(self.mail_setup.busy, |d| d.opacity(0.5).capture_any_mouse_down(|_, _, cx| cx.stop_propagation())).child(control).into_any_element();
        let (id, el) = self.sub_row(selector.into(), labeled(label, None), control);
        // Keyed by the row, not its place: rows that appear (Other's servers) must not
        // restart the drop-in of the rows after them.
        (id, drop_in(div().flex_none().child(el), selector).into_any_element())
    }

    /// The providers as tiles; the one chosen is ringed. Typing an address picks its own.
    fn provider_tiles(&self, cx: &mut Context<Self>) -> Item {
        let chosen = self.mail_setup.provider;
        let was = PROVIDERS.iter().position(|p| *p == chosen);
        let accent = self.theme.accent;
        let tiles = PROVIDERS.into_iter().enumerate().map(|(i, provider)| {
            let selected = provider == chosen;
            let key = ("mail-provider", i as u64);
            let h = self.motion.get(key, Feel::Hover);
            let lit = match self.motion.target(key, Feel::Glide) {
                Some(target) if (target > 0.5) == selected => self.motion.get(key, Feel::Glide).clamp(0., 1.),
                _ => selected as u8 as f32,
            };
            let el = div()
                .id(key)
                .debug_selector(move || format!("mail-provider:{i}"))
                .flex_1()
                .h(px(92.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(9.))
                .rounded(r(12.))
                .border_1()
                .border_color(mix(mix(surface::border().into(), surface::line().into(), h), accent, lit))
                .bg(mix(panel(), fade(accent, 0.1), lit))
                .when(selected, |d| d.shadow(vec![shadow(fade(accent, 0.35), 0., 3.)]))
                .text_size(px(12.5))
                .text_color(mix(surface::muted().into(), surface::ink().into(), lit.max(h)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if was != Some(i) {
                        this.motion.from(key, Feel::Glide, 0., 1.);
                        if let Some(was) = was {
                            this.motion.from(("mail-provider", was as u64), Feel::Glide, 1., 0.);
                        }
                    }
                    this.mail_pick_provider(provider, cx)
                }))
                .child(provider_badge(provider, 34.))
                .child(provider_name(provider));
            self.feel(el, key, cx)
        });
        let row = div()
            .debug_selector(|| "mail-form:provider".into())
            .pb(px(14.))
            .flex()
            .gap(px(10.))
            .when(self.mail_setup.busy, |d| d.opacity(0.5).capture_any_mouse_down(|_, _, cx| cx.stop_propagation()))
            .children(tiles);
        (BARE, row.into_any_element())
    }

    /// Mail › Add Account, or Sign In Again for an account the server refused.
    pub(super) fn mail_form(&self, cx: &mut Context<Self>) -> Vec<Item> {
        let space_name = {
            let b = self.browser.read(cx);
            b.mail_space().and_then(|(_, space)| b.session.space(space.id())).map(|s| s.name.clone())
        };
        let Some(space_name) = space_name else {
            return vec![self.note("Mail is not available in an incognito Space. Switch to another Space to add an account.")];
        };
        let setup = &self.mail_setup;
        let provider = setup.provider;
        let mut out = Vec::new();
        if let Some((account, _)) = &setup.again {
            let who = div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(avatar(&account.name, None, provider_colour(provider), 34.))
                .child(labeled(account.name.clone(), Some(SharedString::from(format!("{} · {}", account.address, provider_name(provider))).into_any_element())));
            out.push(self.sub_row("mail-form:account".into(), who.into_any_element(), div().into_any_element()));
        } else {
            out.push(self.provider_tiles(cx));
            out.push(self.form_row("mail-form:name", "Name", self.field(Field::Mail(MailField::Name), "mail-name", "Your name, as people see it", 280., cx)));
            out.push(self.form_row("mail-form:address", "Email", self.field(Field::Mail(MailField::Address), "mail-address", "you@example.com", 280., cx)));
        }
        if provider.sign_in() == SignIn::Password {
            out.push(self.form_row("mail-form:password", "App password", self.field(Field::Mail(MailField::Password), "mail-password", "Required", 280., cx)));
            if provider == Provider::Other {
                out.push(self.heading("SERVERS".into(), None));
                out.push(self.form_row("mail-form:imap", "Incoming (IMAP)", self.server_fields((Field::Mail(MailField::ImapHost), Field::Mail(MailField::ImapPort)), ("mail-imap-host", "mail-imap-port"), "imap.example.com", cx)));
                out.push(self.form_row("mail-form:smtp", "Outgoing (SMTP)", self.server_fields((Field::Mail(MailField::SmtpHost), Field::Mail(MailField::SmtpPort)), ("mail-smtp-host", "mail-smtp-port"), "smtp.example.com", cx)));
            }
        }
        if setup.again.is_none() {
            out.push(self.heading("AVAILABLE IN".into(), None));
            out.push(self.form_row(
                "mail-form:where",
                "Spaces",
                self.segments_with(
                    "mail-where",
                    vec![(false, format!("This Space ({space_name})").into()), (true, "Every Space".into())],
                    setup.every_space,
                    |this, every, cx| this.mail_set_every_space(every, cx),
                    cx,
                ),
            ));
        }
        out.push(self.mail_form_footer(cx));
        out
    }

    fn mail_form_footer(&self, cx: &mut Context<Self>) -> Item {
        let setup = &self.mail_setup;
        let (busy, again) = (setup.busy, setup.again.is_some());
        let (label, id, enabled) = match setup.provider.sign_in() {
            SignIn::Password => (if busy { "Checking sign-in…" } else if again { "Sign In" } else { "Add Account" }, "mail-add-account", true),
            SignIn::Google => match &setup.google {
                Some(Err(Error::NotSetUp)) => ("Google sign-in is not set up in this build yet", "mail-google", false),
                Some(Err(_)) => ("Sign in with Google", "mail-google", false),
                _ => (if busy { "Waiting for Google…" } else { "Sign in with Google" }, "mail-google", true),
            },
        };
        let go = self
            .button_with(id, "", enabled, enabled && !busy, cx)
            .when(busy, |b| b.child(div().mr(px(6.)).child(spinner(12., gpui::white()))))
            .child(SharedString::from(label))
            .on_click(cx.listener(|this, _, _, cx| this.mail_add_account(cx)));
        let cancel = self.button_with("mail-cancel", "Cancel", false, !busy, cx).on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let error = setup.error.clone().or_else(|| match &setup.google {
            Some(Err(e)) if *e != Error::NotSetUp => Some(e.to_string()),
            _ => None,
        });
        let callout = error.map(|error| {
            div()
                .mb(px(10.))
                .p(px(10.))
                .flex()
                .items_start()
                .gap(px(8.))
                .rounded(r(10.))
                .bg(fade(surface::warn().into(), 0.1))
                .text_size(px(12.))
                .text_color(surface::warn())
                .child(div().flex_none().mt(px(1.)).child(crate::icons::icon("triangle-alert", 14., surface::warn().into())))
                .child(div().debug_selector(|| "mail-error".into()).flex_1().min_w_0().child(SharedString::from(error)))
        });
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().pr(px(16.)).text_size(px(11.5)).text_color(surface::muted()).child(provider_hint(setup.provider)))
            .child(cancel)
            .child(go);
        (BARE, div().pt(px(6.)).flex().flex_col().children(callout).child(bar).into_any_element())
    }

    fn server_fields(&self, fields: (Field, Field), ids: (&'static str, &'static str), placeholder: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let ((host, port), (host_id, port_id)) = (fields, ids);
        div()
            .flex()
            .gap(px(6.))
            .child(self.field(host, host_id, placeholder, 212., cx))
            .child(self.field(port, port_id, "Port", 62., cx))
            .into_any_element()
    }
}
