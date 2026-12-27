//! A setinha dos atalhos. O Windows a desenha por cima de todo atalho e não tem opção para tirar; o que dá para
//! fazer é trocar a imagem dela por uma transparente. Nenhum atalho é alterado.
use crate::config::folder;
use std::path::PathBuf;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

const SIZES: [i32; 7] = [256, 128, 96, 64, 48, 32, 16];

const ICONS: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Shell Icons");

/// A setinha dos atalhos está à mostra? Vale para o Windows inteiro.
pub fn arrows() -> bool {
    let mut n = 0u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, ICONS, w!("29"), RRF_RT_REG_SZ, None, None, Some(&mut n)) }.is_err()
}

/// A imagem que entra no lugar dela. Um ponto quase invisível evita que o Windows a leia como sem transparência,
/// o que viraria um quadrado preto.
pub fn blank() -> PathBuf {
    let path = folder().join("sem-seta.ico");
    if !path.exists() {
        let page = |n: i32| {
            let mut px = vec![0u32; (n * n) as usize];
            px[(n * n / 2 + n / 2) as usize] = 0x01010101;
            (n, px)
        };
        let _ = std::fs::create_dir_all(folder());
        let _ = std::fs::write(&path, ico(&SIZES.map(page)));
    }
    path
}

/// Troca a setinha para o PC inteiro. Só funciona com permissão de administrador.
pub fn set_arrows(on: bool, image: &str) -> windows::core::Result<()> {
    unsafe {
        if on {
            RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, ICONS, w!("29")).ok()
        } else {
            let v: Vec<u16> = format!("{image},0\0").encode_utf16().collect();
            RegSetKeyValueW(HKEY_LOCAL_MACHINE, ICONS, w!("29"), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2).ok()
        }
    }
}

/// Um `.ico` com todos os tamanhos, 32 bits por ponto.
fn ico(pages: &[(i32, Vec<u32>)]) -> Vec<u8> {
    let mut head = vec![0, 0, 1, 0];
    head.extend((pages.len() as u16).to_le_bytes());
    let mut body = vec![];
    let start = 6 + 16 * pages.len();
    for (n, px) in pages {
        let mask = ((*n as usize).div_ceil(32) * 4) * *n as usize;
        let size = 40 + px.len() * 4 + mask;
        let side = if *n >= 256 { 0 } else { *n as u8 };
        head.extend([side, side, 0, 0, 1, 0, 32, 0]);
        head.extend((size as u32).to_le_bytes());
        head.extend(((start + body.len()) as u32).to_le_bytes());
        for v in [40, *n, *n * 2, 1 | 32 << 16, 0, (px.len() * 4) as i32, 0, 0, 0, 0] {
            body.extend(v.to_le_bytes());
        }
        // De baixo para cima, e com a cor sem o alfa embutido
        for row in px.chunks_exact(*n as usize).rev() {
            for p in row {
                let a = p >> 24;
                let c = |s: u32| if a == 0 { 0 } else { ((p >> s & 255) * 255 / a).min(255) as u8 };
                body.extend([c(0), c(8), c(16), a as u8]);
            }
        }
        body.extend(std::iter::repeat_n(0u8, mask));
    }
    head.extend(body);
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arquivo_de_icone_no_formato_certo() {
        let b = ico(&[(256, vec![0xff336699; 256 * 256]), (16, vec![0xff336699; 256])]);
        let at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!((b[2], b[4], b[6], b[22]), (1, 2, 0, 16));
        assert_eq!((at(18), at(34), at(34) + at(30)), (38, 38 + at(14), b.len()));
        // Azul, verde, vermelho e alfa do primeiro ponto
        assert_eq!(b[38 + 40..38 + 44], [0x99, 0x66, 0x33, 0xff]);
    }
}
