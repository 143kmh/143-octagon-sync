//! Native utility surface. Workers and account authorization remain outside the view.
use super::{theme as paint, App};
use eframe::egui::{self, Color32, RichText};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    Account,
    Verifying,
    BootRetry,
    Refreshing,
    Source,
    Scanning,
    Consent,
    Ready,
    Watching,
    Retrying,
    Stopping,
}

fn row(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    ui.label(RichText::new(label).size(13.).color(paint::DIM));
    ui.add(egui::Label::new(RichText::new(value.into()).size(14.).color(paint::TEXT)).wrap());
    ui.end_row();
}
fn when(t: SystemTime) -> String {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => {
            let n = d.as_secs() % 86400;
            format!("{:02}:{:02}:{:02} UTC", n / 3600, n / 60 % 60, n % 60)
        }
        Err(_) => "—".into(),
    }
}
impl App {
    fn t(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.ru {
            ru
        } else {
            en
        }
    }
    fn busy(&self) -> bool {
        self.receiver.is_some() || self.updates.busy()
    }
    fn selected_source(&self) -> bool {
        if self.offline {
            self.mod_root.is_some()
        } else {
            self.folder.is_some()
        }
    }
    fn stage(&self) -> Stage {
        if self.stopping {
            return Stage::Stopping;
        }
        if self.syncing {
            return if self.network_lost {
                Stage::Retrying
            } else {
                Stage::Watching
            };
        }
        if self.receiver.is_some() {
            return if self.operation == "refresh" {
                Stage::Refreshing
            } else {
                Stage::Verifying
            };
        }
        if self.boot_retry.is_some() {
            return Stage::BootRetry;
        }
        if self.token.is_none() {
            return Stage::Account;
        }
        if !self.offline && self.scanning.is_some() {
            return Stage::Scanning;
        }
        if !self.selected_source() {
            return Stage::Source;
        }
        if !self.consent {
            return Stage::Consent;
        }
        Stage::Ready
    }
    fn headline(&self) -> (&'static str, &'static str, Color32) {
        match self.stage() {
            Stage::Account => (
                self.t("Подключите аккаунт", "Connect your account"),
                self.t(
                    "Создайте личный токен в кабинете Octagon.",
                    "Create a personal token in your Octagon cabinet.",
                ),
                paint::LILAC,
            ),
            Stage::BootRetry => (
                self.t("Сервер недоступен", "Server unreachable"),
                self.t(
                    "Повторим подключение с сохранённым токеном.",
                    "We will retry with the saved token.",
                ),
                paint::WARN,
            ),
            Stage::Verifying => (
                self.t("Проверяем аккаунт", "Verifying account"),
                self.t(
                    "Ждём подтверждения от Octagon.",
                    "Waiting for Octagon to confirm your account.",
                ),
                paint::LILAC,
            ),
            Stage::Refreshing => (
                self.t("Обновляем бои", "Refreshing fights"),
                self.t(
                    "Запрашиваем актуальный список боёв.",
                    "Retrieving your current fight list.",
                ),
                paint::LILAC,
            ),
            Stage::Scanning => (
                self.t("Ищем Aimbeast", "Locating Aimbeast"),
                self.t(
                    "Проверяем известные библиотеки Steam.",
                    "Checking known Steam libraries.",
                ),
                paint::LILAC,
            ),
            Stage::Source => (
                self.t("Выберите папку игры", "Select a game folder"),
                self.t(
                    "Укажите свою установку в разделе «Источник».",
                    "Choose your installation under Source.",
                ),
                paint::WARN,
            ),
            Stage::Consent => (
                self.t("Подтвердите источник", "Confirm your source"),
                self.t(
                    "Проверьте папку и разрешите отправку результатов.",
                    "Review the folder and allow score uploads.",
                ),
                paint::WARN,
            ),
            Stage::Ready => (
                self.t("Готов к запуску", "Ready to start"),
                self.t(
                    "Аккаунт и источник готовы. Отправка пока выключена.",
                    "Account and source are ready. Uploads are off.",
                ),
                paint::LILAC,
            ),
            Stage::Watching => (
                self.t("Синхронизация работает", "Watching for results"),
                self.t(
                    "Можно вернуться в игру. Sync проверяет результаты в фоне.",
                    "Return to your game. Sync checks results in the background.",
                ),
                paint::GOOD,
            ),
            Stage::Retrying => (
                self.t("Нет связи с сервером", "Server unreachable"),
                self.t(
                    "Sync повторит запрос автоматически. Не удаляйте файлы игры.",
                    "Sync will retry automatically. Keep your game files.",
                ),
                paint::WARN,
            ),
            Stage::Stopping => (
                self.t("Останавливаем Sync", "Stopping Sync"),
                self.t(
                    "Дожидаемся завершения текущего запроса.",
                    "Waiting for the current request to finish.",
                ),
                paint::WARN,
            ),
        }
    }
    fn account_value(&self) -> String {
        self.manifest
            .as_ref()
            .map(|m| m.profile.nickname.clone())
            .unwrap_or_else(|| self.t("Не подключён", "Not connected").into())
    }
    fn source_value(&self) -> String {
        if self.offline && self.mod_root.is_some() {
            return "UE4SS · Play Offline".into();
        }
        if self.folder.is_some() && !self.offline {
            return self
                .t("Найдена папка истории", "History folder found")
                .into();
        }
        if !self.offline && self.scanning.is_some() {
            return self.t("Поиск…", "Searching…").into();
        }
        if !self.offline && self.candidates.len() > 1 {
            return self
                .t(
                    "Найдено несколько установок",
                    "Multiple installations found",
                )
                .into();
        }
        if self.scanned {
            return self.t("Папка не выбрана", "Folder not selected").into();
        }
        self.t("Не проверено", "Not checked").into()
    }
    fn summary(&self, ui: &mut egui::Ui) {
        let (title, hint, ink) = self.headline();
        paint::panel(ui, |ui| {
            paint::overline(ui, self.t("01   /   СОСТОЯНИЕ", "01   /   STATUS"));
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10., 19.), egui::Sense::hover());
                ui.painter()
                    .circle_stroke(r.center(), 4., egui::Stroke::new(1.0_f32, ink));
                ui.painter().circle_filled(r.center(), 1.7, ink);
                ui.label(RichText::new(title).size(20.).color(paint::INK).strong());
            });
            paint::muted(ui, hint);
            ui.add_space(2.);
            ui.separator();
            egui::Grid::new("sync-status-values")
                .num_columns(2)
                .min_col_width(115.)
                .spacing([9., 8.])
                .show(ui, |ui| {
                    row(ui, self.t("Аккаунт", "Account"), self.account_value());
                    row(ui, "Aimbeast", self.source_value());
                    let pending = match (self.syncing, self.pending) {
                        (true, Some(n)) => n.to_string(),
                        _ => self.t("Не проверено", "Not checked").to_owned(),
                    };
                    row(ui, self.t("Файлы в очереди", "Files queued"), pending);
                    row(
                        ui,
                        self.t("Посл. отправка", "Last upload"),
                        self.last_sent.map(when).unwrap_or_else(|| {
                            self.t("В этом сеансе ещё нет", "None this session").into()
                        }),
                    );
                });
        });
    }
    fn notice(&mut self, ui: &mut egui::Ui) {
        let Some(detail) = self.notice.clone() else {
            return;
        };
        let advice = if detail.contains("401")
            || detail.starts_with("Token revoked")
            || detail.contains("Invalid token")
        {
            self.t(
                "Скопируйте новый личный токен со страницы Sync и подключитесь заново.",
                "Copy a new personal token from the Sync page and reconnect.",
            )
        } else if detail.starts_with("Disconnected; could not remove") {
            self.t("Не удалось удалить сохранённый токен. Отзовите его на сайте, чтобы отменить доступ.","The saved token could not be removed. Revoke it on the website to cancel access.")
        } else if detail.starts_with("Could not update startup preferences") {
            self.t(
                "Не удалось записать настройки. После перезапуска проверьте автозапуск. Если отключаете доступ, отзовите сохранённый токен на сайте.",
                "Settings could not be written. Check auto-resume after restarting. To cancel access, revoke the saved token on the website.",
            )
        } else if detail.starts_with("Could not save token") {
            self.t("Токен действует только в этом сеансе. Чтобы сохранить его, разблокируйте системное хранилище.","Your token is valid for this session only. Unlock the system vault to save it.")
        } else if detail.contains("vault") {
            self.t("Хранилище ключей недоступно. Вставьте токен вручную и не включайте его сохранение.","The credential vault is unavailable. Paste your token and leave Remember off.")
        } else if detail.contains("folder") || detail.contains("directory") {
            self.t(
                "Проверьте расположение и доступ к папке, затем выберите её заново.",
                "Check the folder and its permissions, then select it again.",
            )
        } else {
            self.t(
                "Проверьте соединение и повторите действие. Подробности ниже.",
                "Check your connection and retry. Details are below.",
            )
        };
        egui::Frame::new()
            .fill(paint::SINK)
            .stroke((1., paint::WARN))
            .corner_radius(6)
            .inner_margin(9)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(self.t("Требуется внимание", "Action needed"))
                        .color(paint::WARN)
                        .strong(),
                );
                ui.label(advice);
                egui::CollapsingHeader::new(self.t("Технические детали", "Technical details"))
                    .id_salt("issue-detail")
                    .show(ui, |ui| paint::muted(ui, detail));
                if ui.small_button(self.t("Скрыть", "Dismiss")).clicked() {
                    self.notice = None;
                }
            });
    }
    fn controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.token.is_none() {
            let busy = self.busy();
            ui.add_enabled_ui(!busy, |ui| {
                paint::overline(ui, self.t("02   /   ПОДКЛЮЧЕНИЕ", "02   /   CONNECTION"));
                let token_label = ui
                    .horizontal_wrapped(|ui| {
                        let label =
                            ui.label(self.t("Личный токен Octagon", "Personal Octagon token"));
                        let url = if self.ru {
                            "https://143aim.club/tournaments/octagon/sync"
                        } else {
                            "https://143aim.club/en/tournaments/octagon/sync"
                        };
                        ui.hyperlink_to(self.t("Где взять токен?", "Where to find it"), url);
                        label
                    })
                    .inner;
                let hint = self.t("Вставьте токен", "Paste your token");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.token_input)
                        .password(true)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
                let field = field.labelled_by(token_label.id);
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let remember = self.t(
                    "Сохранить в системном хранилище ключей",
                    "Remember in the system credential vault",
                );
                ui.checkbox(&mut self.remember, remember);
                ui.horizontal_wrapped(|ui| {
                    let has_input = !self.token_input.trim().is_empty();
                    if paint::primary(ui, self.t("Подключить", "Connect"), has_input).clicked()
                        || (enter && has_input)
                    {
                        self.connect(false, true);
                    }
                    if self.boot_retry.is_some()
                        && ui
                            .button(self.t("Пауза подключения", "Pause reconnect"))
                            .clicked()
                    {
                        self.pause_sync();
                    }
                    if ui
                        .add_enabled(
                            !self.busy() && self.preferences.restore_credential,
                            egui::Button::new(
                                self.t("Использовать сохранённый", "Use saved token"),
                            ),
                        )
                        .clicked()
                    {
                        self.connect(true, true);
                    }
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if self.syncing {
                    if paint::primary(ui, self.t("Остановить", "Stop sync"), !self.stopping)
                        .clicked()
                    {
                        self.pause_sync();
                    }
                } else if paint::primary(
                    ui,
                    self.t("Запустить Sync", "Start sync"),
                    self.stage() == Stage::Ready && !self.busy(),
                )
                .clicked()
                {
                    self.start(false);
                }
                #[cfg(any(windows, target_os = "linux"))]
                if self.tray.is_some() && ui.button(self.t("Свернуть", "Minimize")).clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            });
        }
    }
    fn source(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        if self.offline {
            ui.add_enabled_ui(!busy,|ui|{
                paint::muted(ui,self.t("Закройте Aimbeast. Выберите ue4ss в отдельной копии Play Offline вне steamapps (UE4SS 4.0).","Close Aimbeast. Choose ue4ss in a separate Play Offline copy outside steamapps (UE4SS 4.0)."));
                if ui.button(self.t("Выбрать папку ue4ss…","Choose ue4ss folder…")).clicked(){
                    if let Some(p)=rfd::FileDialog::new().pick_folder(){self.mod_root=Some(p);self.consent=false;self.remove_confirm=false;}
                }
                if let Some(root)=self.mod_root.clone(){
                    paint::muted(ui,root.display().to_string());
                    ui.horizontal_wrapped(|ui|{
                        if ui.button(self.t("Установить мод","Install offline mod")).clicked(){
                            let s=match super::super::offline::install(&root){Ok(())=>"Mod ready. Start sync before launching Play Offline.".into(),Err(e)=>format!("Install failed: {e}")};self.line(s);
                        }
                        let label=if self.remove_confirm{self.t("Подтвердить удаление мода и журналов","Confirm removal of mod and journals")}else{self.t("Удалить мод…","Remove mod…")};
                        if ui.button(label).clicked(){
                            if self.remove_confirm{let s=match super::super::offline::remove(&root){Ok(())=>"Mod removed.".into(),Err(e)=>format!("Removal stopped: {e}")};self.line(s);self.consent=false;}
                            self.remove_confirm=!self.remove_confirm;
                        }
                        if self.remove_confirm&&ui.button(self.t("Отмена","Cancel")).clicked(){self.remove_confirm=false;}
                    });
                    let note=self.t("Разрешить отправку результата, ID сценария, названия, режима и времени","Allow sending matched scores, scenario IDs, names, modes and times");
                    ui.checkbox(&mut self.consent,note);
                }
            });
            return;
        }
        ui.add_enabled_ui(!busy&&self.scanning.is_none(),|ui|{
            ui.horizontal_wrapped(|ui|{
                if ui.button(self.t("Найти Aimbeast","Find Aimbeast")).clicked(){self.find_folders(None);}
                if ui.button(self.t("Выбрать папку…","Choose folder…")).clicked(){
                    if let Some(p)=rfd::FileDialog::new().pick_folder(){self.find_folders(Some(p));}
                }
            });
            if self.candidates.len()>1{
                let selected=self.folder.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||self.t("Выберите установку","Choose an installation").into());
                let changed = egui::ComboBox::from_id_salt("normal-directory").width(ui.available_width()-12.).selected_text(selected).show_ui(ui,|ui|{
                    self.candidates.iter().find(|path| {
                        let selected = self.folder.as_ref() == Some(*path);
                        ui.selectable_label(selected, path.display().to_string()).clicked() && !selected
                    }).cloned()
                }).inner.flatten();
                if let Some(path) = changed {
                    self.cancel_resume(false);
                    self.folder = Some(path);
                    self.consent = false;
                }
            }
            if let Some(folder)=&self.folder{paint::muted(ui,folder.display().to_string());}else{paint::muted(ui,self.t("Подойдёт папка Aimbeast или его библиотека Steam.","Choose your Aimbeast folder or its Steam library."));}
            paint::muted(ui,self.t("Общий ПК? Останови Sync перед сменой Steam-аккаунта: файл истории не указывает игрока.","Shared PC? Stop Sync before switching Steam accounts: history files do not identify the player."));
            let note=self.t("Разрешить отправку истории Normal и Ranked для моих боёв","Allow Normal and Ranked history uploads for my active fights");
            if ui.add_enabled(self.folder.is_some(),egui::Checkbox::new(&mut self.consent,note)).changed() && !self.consent {
                self.cancel_resume(false);
            }
            if self.folder.is_some() && self.token_saved {
                let label = self.t("Возобновлять Sync при следующих запусках", "Resume Sync on future launches");
                if ui.checkbox(&mut self.resume_enabled, label).changed() && !self.resume_enabled {
                    self.cancel_resume(false);
                }
                paint::muted(ui, self.t("Первый запуск разрешает автосинхронизацию для этой папки, токена и маршрута. «Остановить» ставит её на паузу.", "Your first start authorizes this folder, token and route. Stop sync pauses automatic resume."));
            }
            if self.folder.is_some(){paint::muted(ui,self.t("Только файлы сценариев активных боёв. Если папки Ranked нет, Normal всё равно работает.","Only files for active scenarios. Normal works without a Ranked folder."));}
        });
    }
    fn matches(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.manifest else {
            return;
        };
        let extra = m.v2_fights.as_deref().unwrap_or(&[]);
        ui.horizontal_wrapped(|ui| {
            if let Some(a) = &self.avatar {
                ui.add(egui::Image::new((a.id(), egui::vec2(32., 32.))));
            }
            ui.label(
                RichText::new(format!(
                    "{}  ·  {} Elo  ·  {}  ·  {}",
                    m.profile.nickname,
                    m.profile
                        .elo
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "—".into()),
                    m.profile.division.as_deref().unwrap_or("—"),
                    m.profile.status
                ))
                .color(paint::INK),
            );
        });
        if let Some(f) = &m.fight {
            let names = f
                .opponents
                .iter()
                .map(|o| o.nickname.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            ui.label(
                RichText::new(format!(
                    "{} {}   /   vs {}",
                    self.t("Неделя", "Week"),
                    f.week,
                    names
                ))
                .strong(),
            );
            paint::muted(
                ui,
                format!(
                    "{} · {} {}",
                    f.state,
                    self.t("Дедлайн:", "Deadline:"),
                    f.cutoff
                ),
            );
            for s in &f.scenarios {
                ui.label(format!(
                    "{:02}   {}   /   {}",
                    s.slot,
                    s.name,
                    s.score.as_deref().unwrap_or("—")
                ));
                paint::muted(
                    ui,
                    format!(
                        "{} · {}",
                        s.category.as_deref().unwrap_or("—"),
                        if self.offline {
                            f.mod_policy.as_deref().unwrap_or("Offline")
                        } else if s.baseline {
                            self.t("База зафиксирована", "Baseline recorded")
                        } else {
                            self.t("Ожидает базу", "Awaiting baseline")
                        }
                    ),
                );
            }
            if f.scenarios.is_empty() {
                paint::muted(ui, self.t("Ожидает драфта.", "Waiting for draft."));
            }
        }
        for f in extra {
            ui.separator();
            ui.label(RichText::new(format!("{}   /   vs {}", f.mode, f.opponent)).strong());
            paint::muted(
                ui,
                format!(
                    "{} · {} {}",
                    f.state,
                    self.t("Дедлайн:", "Deadline:"),
                    f.cutoff
                ),
            );
            if f.state == "FINALIZING" {
                paint::muted(
                    ui,
                    format!(
                        "{} {}",
                        self.t("Доп. срок:", "Grace deadline:"),
                        f.finalize_at
                    ),
                );
            }
            for s in &f.scenarios {
                ui.label(format!(
                    "{:02}   {} · {}   /   {} : {}",
                    s.slot,
                    s.name,
                    s.play_mode,
                    s.score.as_deref().unwrap_or("—"),
                    s.opponent_score.as_deref().unwrap_or("—")
                ));
                if s.cutoff != f.cutoff {
                    paint::muted(
                        ui,
                        format!(
                            "{} {}",
                            self.t("Дедлайн сценария:", "Scenario deadline:"),
                            s.cutoff
                        ),
                    );
                }
            }
        }
        if m.v2_fights.is_none() && m.v2_mod.is_some() {
            paint::muted(
                ui,
                self.t(
                    "Показ быстрых боёв недоступен на этом сервере; синхронизация не отключена.",
                    "This server does not expose the multi-fight display. V2 sync can still run.",
                ),
            );
        } else if m.fight.is_none() && extra.is_empty() {
            paint::muted(ui,self.t("Активных боёв нет. При работающем Sync следующий появится автоматически.","No active fights. While Sync is running, the next fight appears automatically."));
        }
        if ui
            .add_enabled(
                !self.busy(),
                egui::Button::new(self.t("Обновить бои", "Refresh fights")),
            )
            .clicked()
        {
            self.refresh_fights();
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let active = self.busy();
        let idle = !active;
        ui.horizontal(|ui| {
            ui.label("Язык / Language");
            if ui.selectable_label(self.ru, "RU").clicked() {
                self.ru = true;
            }
            if ui.selectable_label(!self.ru, "EN").clicked() {
                self.ru = false;
            }
        });
        #[cfg(windows)]
        {
            let label = self.t("Запускать при входе в Windows", "Start with Windows");
            if ui.checkbox(&mut self.startup, label).changed()
                && !super::super::startup::set(self.startup)
            {
                self.startup = super::super::startup::enabled();
                self.line("Windows could not change the startup entry.".into());
            }
        }
        ui.add_enabled_ui(idle,|ui|{
            let relay=self.t("Запасной RU-маршрут при сбое основного","Use protected RU fallback if the main server fails");
            let mut value = self.relay;
            if ui.add_enabled(super::super::relay_client::configured(), egui::Checkbox::new(&mut value,relay)).changed(){
                self.change_relay(value);
            }
            if super::super::RU_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                ui.label(self.t("Подключено через защищённый RU-маршрут","Connected through protected RU fallback"));
            }
            paint::muted(ui,self.t("При сбое основной связи токен и результаты шифруются для сервера 143 до отправки на зеркало.","If the main route fails, your token and results are encrypted for the 143 server before reaching the mirror."));
            #[cfg(windows)] if ui.checkbox(&mut self.offline,"UE4SS · Play Offline").changed(){self.cancel_resume(false);self.consent=false;self.remove_confirm=false;self.pending=None;}
            let forget=if self.token.is_some(){self.t("Отключить аккаунт и удалить токен","Disconnect and forget token")}else{self.t("Удалить сохранённый токен","Forget saved token")};
            if ui.button(forget).clicked(){self.forget();}
        });
        ui.separator();
        if self.updates.ui(ui, idle) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    pub(super) fn dashboard(&mut self, ctx: &egui::Context) {
        let panel = egui::Frame::new()
            .fill(paint::BG)
            .inner_margin(egui::Margin::symmetric(19, 13));
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("sync-window")
                .show(ui, |ui| {
                    paint::masthead(
                        ui,
                        self.heading_font.clone(),
                        self.t(
                            "Клиент синхронизации результатов Aimbeast",
                            "Aimbeast result synchronization client",
                        ),
                    );
                    ui.add_space(3.);
                    self.summary(ui);
                    self.notice(ui);
                    let connected = self.token.is_some();
                    if !connected {
                        paint::panel(ui, |ui| self.controls(ui, ctx));
                    }
                    let source_open = connected && (!self.consent || !self.selected_source());
                    // Separate setup and compact states: discovering/connecting an account must reveal the next step.
                    egui::CollapsingHeader::new(
                        RichText::new(self.t("Источник · Aimbeast", "Source · Aimbeast"))
                            .color(paint::INK)
                            .strong(),
                    )
                    .id_salt(("source", source_open))
                    .default_open(source_open)
                    .show(ui, |ui| self.source(ui));
                    if connected {
                        self.controls(ui, ctx);
                    }
                    if let Some(m) = &self.manifest {
                        let n = usize::from(m.fight.is_some())
                            + m.v2_fights.as_ref().map_or(0, Vec::len);
                        egui::CollapsingHeader::new(format!(
                            "{}  ·  {}",
                            self.t("Мои бои", "My fights"),
                            n
                        ))
                        .id_salt("fights")
                        .show(ui, |ui| self.matches(ui));
                    }
                    egui::CollapsingHeader::new(self.t("Настройки", "Settings"))
                        .id_salt("settings")
                        .show(ui, |ui| self.settings(ui, ctx));
                    egui::CollapsingHeader::new(self.t("Диагностика", "Diagnostics"))
                        .id_salt("diagnostics")
                        .show(ui, |ui| {
                            if ui
                                .small_button(self.t("Очистить журнал", "Clear session log"))
                                .clicked()
                            {
                                self.log.clear();
                            }
                            egui::ScrollArea::vertical()
                                .id_salt("log")
                                .max_height(142.)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for line in &self.log {
                                        ui.label(
                                            RichText::new(line)
                                                .monospace()
                                                .size(12.)
                                                .color(paint::DIM),
                                        );
                                    }
                                });
                        });
                    ui.separator();

                    ui.horizontal_wrapped(|ui| {
                        paint::overline(
                            ui,
                            concat!(
                                "143   /   OCTAGON SYNC    ·    v",
                                env!("CARGO_PKG_VERSION")
                            ),
                        );
                        if ui
                            .small_button(if self.ru { "English" } else { "Русский" })
                            .clicked()
                        {
                            self.ru = !self.ru;
                        }
                    });
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disconnected_is_not_connected_or_watching() {
        let a = App::default();
        assert_eq!(a.stage(), Stage::Account);
        assert_eq!(a.pending, None);
        assert!(a.last_sent.is_none());
    }
    #[test]
    fn link_without_selected_folder_does_not_enable_sync() {
        let mut a = App::default();
        a.token = Some("test fixture".into());
        assert_eq!(a.stage(), Stage::Source);
    }
    #[test]
    fn explicit_source_consent_then_ready() {
        let mut a = App::default();
        a.token = Some("test".into());
        a.folder = Some("Normal".into());
        assert_eq!(a.stage(), Stage::Consent);
        a.consent = true;
        assert_eq!(a.stage(), Stage::Ready);
        a.syncing = true;
        assert_eq!(a.stage(), Stage::Watching);
        a.network_lost = true;
        assert_eq!(a.stage(), Stage::Retrying);
        a.stopping = true;
        assert_eq!(a.stage(), Stage::Stopping);
    }
    #[test]
    fn implicit_missing_vault_is_not_an_incident() {
        let mut a = App::default();
        a.line("No credential vault; manual session available.".into());
        assert!(a.notice.is_none());
        a.line("Credential vault unavailable; paste token manually.".into());
        assert!(a.notice.is_some());
    }
    #[test]
    fn receipts_and_recovery_change_only_their_own_state() {
        let mut a = App::default();
        let notifier = a.channel();
        let ctx = egui::Context::default();
        let t = UNIX_EPOCH + std::time::Duration::from_secs(123);
        assert!(notifier
            .send(super::super::Event::Signal(
                super::super::SyncSignal::Queue { pending: Some(2) },
                t
            ))
            .is_ok());
        assert!(notifier
            .send(super::super::Event::Signal(
                super::super::SyncSignal::ConnectionLost,
                t
            ))
            .is_ok());
        a.drain(&ctx);
        assert_eq!(a.pending, Some(2));
        assert!(a.network_lost);
        assert!(a.last_sent.is_none());
        assert!(notifier
            .send(super::super::Event::Signal(
                super::super::SyncSignal::ConnectionRestored,
                t
            ))
            .is_ok());
        assert!(notifier
            .send(super::super::Event::Signal(
                super::super::SyncSignal::ResultSent,
                t
            ))
            .is_ok());
        a.drain(&ctx);
        assert_eq!(a.last_sent, Some(t));
        assert!(!a.network_lost);
        assert_eq!(a.pending, Some(2));
    }
    #[test]
    fn timestamps_are_utc_and_not_guessed() {
        assert_eq!(
            when(UNIX_EPOCH + std::time::Duration::from_secs(3699)),
            "01:01:39 UTC"
        );
    }
}
