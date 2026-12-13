use adw::prelude::*;
use gtk::{gio, glib};

use crate::i18n::{N_, tr};
use crate::output::save::Format;
use crate::output::{self, filename};
use crate::settings::{
    AFTER_SAVE_COMMAND, AUTO_SAVE, CAPTURE_DELAY, COPY_TO_CLIPBOARD, FILENAME_TEMPLATE,
    IMAGE_FORMAT, INCLUDE_POINTER, JPEG_QUALITY, OCR_LANGUAGES, REMEMBER_LAST_REGION,
    RUN_IN_BACKGROUND, SAVE_DIRECTORY, SHOW_MAGNIFIER, SHOW_NOTIFICATION, SHOW_TRAY_ICON,
    START_ON_LOGIN,
};

const WIDGET_NAME: &str = "markshot-preferences";

/// Show the Preferences window, reusing it if it's already open.
pub fn present(app: &adw::Application, settings: &gio::Settings) {
    if let Some(window) = app
        .windows()
        .into_iter()
        .find(|w| w.widget_name() == WIDGET_NAME)
    {
        window.present();
        return;
    }
    build(app, settings).present();
}

fn build(app: &adw::Application, settings: &gio::Settings) -> adw::ApplicationWindow {
    let tray_banner = adw::Banner::builder()
        .title(tr("The top-bar icon needs tray support: install the AppIndicator extension (gnome-shell-extension-appindicator) and log in again."))
        .revealed(false)
        .build();

    let stack = adw::ViewStack::new();
    for page in [
        general_page(settings),
        capture_page(settings),
        super::shortcuts::page(settings),
    ] {
        let name = page.title().to_lowercase();
        let icon = page.icon_name();
        stack.add_titled_with_icon(
            &page,
            Some(&name),
            &page.title(),
            icon.as_deref().unwrap_or(""),
        );
    }
    let header = adw::HeaderBar::builder()
        .title_widget(
            &adw::ViewSwitcher::builder()
                .stack(&stack)
                .policy(adw::ViewSwitcherPolicy::Wide)
                .build(),
        )
        .build();
    let menu = gio::Menu::new();
    menu.append(Some(tr("About MarkShot").as_str()), Some("app.about"));
    header.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(tr("Main Menu"))
            .menu_model(&menu)
            .primary(true)
            .build(),
    );

    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.add_top_bar(&tray_banner);
    content.set_content(Some(&stack));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(tr("MarkShot Preferences"))
        .default_width(560)
        .default_height(560)
        .content(&content)
        .build();
    window.set_widget_name(WIDGET_NAME);

    watch_tray_support(app, settings, &tray_banner);
    window
}

fn general_page(settings: &gio::Settings) -> adw::PreferencesPage {
    let show_tray = switch_row(
        settings,
        SHOW_TRAY_ICON,
        tr("Show in Top Bar").as_str(),
        tr("Show the MarkShot icon with the capture menu in the top bar").as_str(),
    );
    let top_bar = adw::PreferencesGroup::builder()
        .title(tr("Top Bar"))
        .build();
    top_bar.add(&show_tray);

    let start_on_login = switch_row(
        settings,
        START_ON_LOGIN,
        tr("Start on Login").as_str(),
        tr("Start MarkShot in the background when you log in").as_str(),
    );
    let run_in_background = switch_row(
        settings,
        RUN_IN_BACKGROUND,
        tr("Run in Background").as_str(),
        tr("Keep running after closing windows, so shortcuts respond instantly and copied images stay on the clipboard").as_str(),
    );
    let background = adw::PreferencesGroup::builder()
        .title(tr("Background"))
        .build();
    background.add(&start_on_login);
    background.add(&run_in_background);

    let page = adw::PreferencesPage::builder()
        .title(tr("General"))
        .icon_name("preferences-system-symbolic")
        .build();
    page.add(&top_bar);
    page.add(&background);
    page.add(&after_capture_group(settings));
    page.add(&saving_group(settings));
    page
}

fn capture_page(settings: &gio::Settings) -> adw::PreferencesPage {
    let delay = adw::SpinRow::builder()
        .title(tr("Delay"))
        .subtitle(tr(
            "Seconds to wait before capturing, with a countdown (also in the top-bar menu)",
        ))
        .adjustment(&gtk::Adjustment::new(0.0, 0.0, 60.0, 1.0, 5.0, 0.0))
        .numeric(true)
        .build();
    settings.bind(CAPTURE_DELAY, &delay, "value").build();

    let group = adw::PreferencesGroup::builder()
        .title(tr("Capture"))
        .build();
    group.add(&delay);
    group.add(&switch_row(
        settings,
        INCLUDE_POINTER,
        tr("Include Pointer").as_str(),
        tr("Draw the mouse pointer into screenshots").as_str(),
    ));

    let page = adw::PreferencesPage::builder()
        .title(tr("Capture"))
        .icon_name("camera-photo-symbolic")
        .build();
    page.add(&group);
    page.add(&region_group(settings));
    page.add(&super::window_detection::group());
    page.add(&text_group(settings));
    page
}

/// Copy Text (tesseract): the languages, or how to get it.
fn text_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Text Recognition"))
        .build();
    if !crate::output::ocr::available() {
        group.set_description(Some(&tr(
            "Install tesseract-ocr to copy the text in a selection (Ctrl+T).",
        )));
        return group;
    }
    group.set_description(Some(&tr(
        "Copy Text (Ctrl+T) reads the text in a selection with tesseract.",
    )));
    let languages = adw::EntryRow::builder()
        .title(tr("Languages (for example eng+deu)"))
        .show_apply_button(true)
        .build();
    languages.set_text(&settings.string(OCR_LANGUAGES));
    {
        let settings = settings.clone();
        languages.connect_apply(move |row| {
            let _ = settings.set_string(OCR_LANGUAGES, row.text().trim());
        });
    }
    group.add(&languages);
    group
}

fn region_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Region Selection"))
        .build();
    group.add(&switch_row(
        settings,
        SHOW_MAGNIFIER,
        tr("Show Magnifier").as_str(),
        tr("Zoom in on the pixels under the pointer while selecting (Space toggles it)").as_str(),
    ));
    group.add(&switch_row(
        settings,
        REMEMBER_LAST_REGION,
        tr("Remember Last Region").as_str(),
        tr("Start with the previously captured area selected").as_str(),
    ));
    group
}

fn after_capture_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("After Capture"))
        .build();
    group.add(&switch_row(
        settings,
        COPY_TO_CLIPBOARD,
        tr("Copy to Clipboard").as_str(),
        tr("Also copy every capture to the clipboard (Quick Copy always does)").as_str(),
    ));
    group.add(&switch_row(
        settings,
        SHOW_NOTIFICATION,
        tr("Show Notification").as_str(),
        tr("Notify after saving, with Open and Show in Folder").as_str(),
    ));
    group
}

fn saving_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Saving"))
        .description(tr("Quick Copy never saves a file."))
        .build();
    group.add(&switch_row(
        settings,
        AUTO_SAVE,
        tr("Save Automatically").as_str(),
        tr("Save every capture to the screenshots folder").as_str(),
    ));
    group.add(&folder_row(settings));
    group.add(&template_row(settings));
    group.add(&command_row(settings));
    group.add(&format_row(settings));
    group.add(&quality_row(settings));
    group
}

/// Image format values, in the order the Format row lists them.
const FORMATS: [(&str, &str); 3] = [
    ("png", "PNG"),
    ("jpeg", "JPEG"),
    ("webp", N_("WebP (lossless)")),
];

fn format_row(settings: &gio::Settings) -> adw::ComboRow {
    let row = adw::ComboRow::builder()
        .title(tr("Format"))
        .subtitle(tr(
            "PNG and WebP keep every pixel; JPEG makes smaller files",
        ))
        .model(&gtk::StringList::new(
            &FORMATS
                .map(|(_, label)| tr(label))
                .each_ref()
                .map(String::as_str),
        ))
        .build();
    settings
        .bind(IMAGE_FORMAT, &row, "selected")
        .mapping(|value, _| {
            let name = value.get::<String>()?;
            let index = FORMATS.iter().position(|(n, _)| *n == name).unwrap_or(0);
            Some((index as u32).to_value())
        })
        .set_mapping(|value, _| {
            let index = value.get::<u32>().ok()? as usize;
            FORMATS.get(index).map(|(name, _)| name.to_variant())
        })
        .build();
    row
}

/// JPEG quality; only shown while the format is JPEG.
fn quality_row(settings: &gio::Settings) -> adw::SpinRow {
    let row = adw::SpinRow::builder()
        .title(tr("JPEG Quality"))
        .subtitle(tr("Higher looks better and makes larger files"))
        .adjustment(&gtk::Adjustment::new(90.0, 50.0, 100.0, 1.0, 5.0, 0.0))
        .numeric(true)
        .build();
    settings.bind(JPEG_QUALITY, &row, "value").build();
    settings
        .bind(IMAGE_FORMAT, &row, "visible")
        .get_only()
        .mapping(|value, _| Some((value.get::<String>()? == "jpeg").to_value()))
        .build();
    row
}

/// Shows the screenshots folder, with a button to choose another one.
fn folder_row(settings: &gio::Settings) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(tr("Screenshots Folder"))
        .subtitle_selectable(true)
        .build();
    let update_subtitle = glib::clone!(
        #[weak]
        row,
        #[strong]
        settings,
        move || row.set_subtitle(&output::save_dir(&settings).display().to_string())
    );
    update_subtitle();
    let handler = settings.connect_changed(Some(SAVE_DIRECTORY), move |_, _| update_subtitle());
    let settings_for_destroy = settings.clone();
    let handler = std::cell::Cell::new(Some(handler));
    row.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            settings_for_destroy.disconnect(handler);
        }
    });

    let choose = gtk::Button::builder()
        .icon_name("folder-open-symbolic")
        .tooltip_text(tr("Choose Folder"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    choose.connect_clicked(glib::clone!(
        #[strong]
        settings,
        move |button| {
            let dialog = gtk::FileDialog::builder()
                .title(tr("Choose Screenshots Folder"))
                .modal(true)
                .initial_folder(&gio::File::for_path(output::save_dir(&settings)))
                .build();
            let parent = button.root().and_downcast::<gtk::Window>();
            let settings = settings.clone();
            dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, move |result| {
                if let Ok(folder) = result
                    && let Some(path) = folder.path()
                    && let Err(err) = settings.set_string(SAVE_DIRECTORY, &path.to_string_lossy())
                {
                    eprintln!("markshot: could not save the folder setting: {err}");
                }
            });
        }
    ));
    row.add_suffix(&choose);
    row.set_activatable_widget(Some(&choose));
    row
}

/// Filename template entry with a live example underneath.
/// The after-save command, applied with the row's ✓ button.
fn command_row(settings: &gio::Settings) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(tr("Run After Saving (%f is the file)"))
        .show_apply_button(true)
        .tooltip_text(tr(
            "A command run with each saved screenshot, e.g. an upload script. The first line it prints, such as a link, is shown in a notification.",
        ))
        .build();
    row.set_text(&settings.string(AFTER_SAVE_COMMAND));
    let settings = settings.clone();
    row.connect_apply(move |row| {
        let _ = settings.set_string(AFTER_SAVE_COMMAND, row.text().trim());
    });
    row
}

fn template_row(settings: &gio::Settings) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(tr("Filename Template"))
        .show_apply_button(true)
        .build();
    row.set_text(&settings.string(FILENAME_TEMPLATE));

    let example = gtk::Label::builder()
        .css_classes(["dim-label", "caption"])
        .valign(gtk::Align::Center)
        .build();
    let update_example = glib::clone!(
        #[weak]
        example,
        #[strong]
        settings,
        move |template: &str| {
            let template = if template.trim().is_empty() {
                filename::DEFAULT_TEMPLATE
            } else {
                template
            };
            let name = filename::expand(template, &filename::Timestamp::now(), 1);
            let extension = Format::from_settings(&settings).extension();
            example.set_text(&format!("{name}.{extension}"));
        }
    );
    update_example(&row.text());
    row.add_suffix(&example);
    let format_changed = settings.connect_changed(
        Some(IMAGE_FORMAT),
        glib::clone!(
            #[weak]
            row,
            #[strong]
            update_example,
            move |_, _| update_example(&row.text())
        ),
    );
    let handler = std::cell::Cell::new(Some(format_changed));
    let settings_for_destroy = settings.clone();
    row.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            settings_for_destroy.disconnect(handler);
        }
    });

    row.connect_changed(glib::clone!(
        #[strong]
        update_example,
        move |row| update_example(&row.text())
    ));
    row.connect_apply(glib::clone!(
        #[strong]
        settings,
        move |row| {
            let text = row.text();
            let value = if text.trim().is_empty() {
                filename::DEFAULT_TEMPLATE
            } else {
                text.as_str()
            };
            if let Err(err) = settings.set_string(FILENAME_TEMPLATE, value) {
                eprintln!("markshot: could not save the filename template: {err}");
            }
            row.set_text(value);
        }
    ));
    row
}

fn switch_row(settings: &gio::Settings, key: &str, title: &str, subtitle: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build();
    settings.bind(key, &row, "active").build();
    row
}

/// Reveal the banner when the icon is enabled but no tray host
/// (`org.kde.StatusNotifierWatcher`) is running, e.g. on Debian GNOME without
/// the AppIndicator extension.
fn watch_tray_support(app: &adw::Application, settings: &gio::Settings, banner: &adw::Banner) {
    let Some(connection) = app.dbus_connection() else {
        return;
    };

    let update = {
        let banner = banner.downgrade();
        let settings = settings.clone();
        let connection = connection.clone();
        move || {
            let banner = banner.clone();
            let settings = settings.clone();
            let connection = connection.clone();
            glib::spawn_future_local(async move {
                let has_host = tray_host_running(&connection).await;
                if let Some(banner) = banner.upgrade() {
                    banner.set_revealed(settings.boolean(SHOW_TRAY_ICON) && !has_host);
                }
            });
        }
    };

    update();
    let on_setting = update.clone();
    let handler = settings.connect_changed(Some(SHOW_TRAY_ICON), move |_, _| on_setting());
    let subscription = connection.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some("org.kde.StatusNotifierWatcher"),
        gio::DBusSignalFlags::NONE,
        move |_| update(),
    );

    // Disconnect when the window goes away (dropping the subscription unsubscribes).
    let settings = settings.clone();
    let handler = std::cell::Cell::new(Some(handler));
    let subscription = std::cell::Cell::new(Some(subscription));
    banner.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            settings.disconnect(handler);
        }
        drop(subscription.take());
    });
}

async fn tray_host_running(connection: &gio::DBusConnection) -> bool {
    let reply = connection
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&("org.kde.StatusNotifierWatcher",).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("valid type string")),
            gio::DBusCallFlags::NONE,
            1000,
        )
        .await;
    match reply {
        Ok(reply) => reply.get::<(bool,)>().is_some_and(|(owned,)| owned),
        // If we can't tell, don't nag.
        Err(_) => true,
    }
}
