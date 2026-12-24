//! Prism: ilha dinâmica para Windows, com vidro líquido de verdade: a tela atrás dela entorta na borda.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod core;
mod gfx;
mod pages;
mod services;
mod shell;
#[cfg(debug_assertions)]
mod shots;
mod theme;
mod ui;

fn main() {
    // Reaberta por ela mesma: espera a antiga fechar
    if std::env::args().any(|a| a == "--reaberta") {
        std::thread::sleep(std::time::Duration::from_millis(900));
    }
    if std::env::var_os("ISLAND_TESTE").is_none() && !services::system::take_over() {
        services::system::error_box("O Prism que já estava aberto não quis fechar. Saia dele e tente de novo.");
        return;
    }
    if !cfg!(debug_assertions) && std::env::var_os("ISLAND_TESTE").is_none() {
        services::system::rename_autostart();
    }
    if let Err(e) = shell::run() {
        services::system::error_box(&format!("O Prism não conseguiu abrir.\n\n{e}"));
    }
}
