//! As abas. Cada uma recebe a área onde pode desenhar e o `Core`, com configurações e serviços.
pub mod assistant;
pub mod clips;
pub mod focus;
pub mod home;
pub mod mixer;
pub mod notes;
pub mod search;
pub mod settings;
pub mod shelf;
pub mod stats;
pub mod themes;
pub mod tools;

/// Nome do arquivo sem pasta nem extensão.
pub fn stem(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn stem_handles_both_slashes() {
        assert_eq!(super::stem("C:/a b/;/king.ahk"), "king");
        assert_eq!(super::stem("C:\\x\\app.v2.exe"), "app.v2");
        assert_eq!(super::stem("nada"), "nada");
    }
}
