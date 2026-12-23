use gtk::gio::prelude::*;
use splash_terminal::{APP_ID, args, gui, ui};

fn main() -> gtk::glib::ExitCode {
    let app = ui::application(APP_ID, gtk::gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    app.connect_startup(gui::startup);
    app.connect_activate(|app| {
        gui::open(app, Default::default());
    });
    app.connect_command_line(gui::command_line);
    app.run_with_args(&args::sealed(std::env::args_os()))
}
