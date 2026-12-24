//! Bandeja: arquivos soltos na ilha para usar depois. Guarda só o caminho, nunca mexe no arquivo.
use crate::config::{load_json, save_json};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, OleFlushClipboard, OleInitialize, OleSetClipboard, OleUninitialize};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILCreateFromPathW, ILFree, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
};
use windows::core::{HSTRING, Result};

#[derive(Default)]
pub struct Shelf {
    pub files: Vec<String>,
}

impl Shelf {
    /// Abre a lista salva, sem o que já foi apagado ou movido.
    pub fn load() -> Self {
        let mut files: Vec<String> = load_json("bandeja.json");
        files.retain(|f| std::path::Path::new(f).exists());
        Self { files }
    }

    pub fn add(&mut self, path: &str) {
        self.files.retain(|f| f != path);
        self.files.insert(0, path.into());
        self.files.truncate(40);
        save_json("bandeja.json", &self.files);
    }

    pub fn remove(&mut self, path: &str) {
        self.files.retain(|f| f != path);
        save_json("bandeja.json", &self.files);
    }

    pub fn clear(&mut self) {
        self.files.clear();
        save_json("bandeja.json", &self.files);
    }
}

/// Objeto do Explorador que representa os arquivos, para arrastar ou copiar.
fn data_object(files: &[String]) -> Result<IDataObject> {
    unsafe {
        let ids: Vec<*const ITEMIDLIST> =
            files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_str())) as *const _).filter(|p: &*const ITEMIDLIST| !p.is_null()).collect();
        let list = SHCreateShellItemArrayFromIDLists(&ids).and_then(|a: IShellItemArray| a.BindToHandler(None, &BHID_DataObject));
        ids.iter().for_each(|&p| ILFree(Some(p)));
        list
    }
}

/// Começa a arrastar para fora da ilha. Só volta quando o usuário solta.
pub fn drag_out(hwnd: HWND, files: &[String]) {
    unsafe {
        if let Ok(data) = data_object(files) {
            let _ = SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK);
        }
    }
}

/// Copia os arquivos como o Ctrl+C do Explorador.
pub fn copy_files(files: &[String]) -> Result<()> {
    unsafe {
        OleInitialize(None)?;
        let done = data_object(files).and_then(|d| OleSetClipboard(&d)).and_then(|_| OleFlushClipboard());
        OleUninitialize();
        done
    }
}
