//! O que o app principal (Prism Central) e as extensões têm em comum.
pub mod apps;
pub mod bar;
pub mod chain;
pub mod config;
pub mod corner;
pub mod desk;
pub mod dock;
pub mod drop;
pub mod ext;
pub mod eye;
pub mod folders;
pub mod glass;
pub mod launcher;
pub mod motion;
pub mod popup;
pub mod setup;
pub mod surface;
pub mod switcher;
pub mod tiles;
pub mod sys;
pub mod winkey;

use windows::Win32::UI::WindowsAndMessaging::WM_APP;
use windows::core::{PCWSTR, w};

/// Nome das janelas. Nos testes é outro, para não mexer no programa que a pessoa está usando.
pub fn class() -> PCWSTR {
    if testing() { w!("PrismShellTeste") } else { w!("PrismShell") }
}

pub fn testing() -> bool {
    std::env::var_os("PRISM_CASA").is_some()
}

pub const WM_APPBAR: u32 = WM_APP + 1;
/// Mensagem registrada que o app principal manda depois de mudar as configurações de uma extensão.
pub const RELOAD: PCWSTR = w!("PrismRecarregar");
/// Mensagem registrada de um botão do app principal; o número diz qual.
pub const ACTION: PCWSTR = w!("PrismAcao");
