//! Coisas arrastadas do Windows para o Dock. Em cima de um ícone, quem decide é o próprio Windows, como se fosse
//! no Explorador: um programa abre o arquivo, uma pasta o recebe, a Lixeira joga fora. Entre dois ícones, fixa.
use crate::config::Pin;
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::{Ref, Result, implement};

/// Lugar de um ícone na tela que pode receber algo.
#[derive(Clone, PartialEq, Debug)]
pub struct Zone {
    pub id: String,
    /// Caminho que o Windows entende
    pub target: String,
    /// Do começo ao fim do miolo do ícone; fora dele é "entre os ícones"
    pub x: (i32, i32),
    pub top: i32,
}

/// O que está sendo arrastado agora por cima do Dock.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Carry {
    pub x: i32,
    /// Ícone que vai receber; `None` é entre os ícones
    pub into: Option<String>,
    pub pins: Vec<Pin>,
}

/// Aviso para o laço principal: algo mudou, saiu ou foi solto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Notice {
    Over,
    Gone,
    Landed,
}

#[derive(Default)]
struct State {
    zones: Vec<Zone>,
    carry: Option<Carry>,
    data: Option<IDataObject>,
    /// Quem está recebendo: ícone, alvo do Windows e o que ele faria
    into: Option<(String, IDropTarget, DROPEFFECT)>,
    refused: Option<String>,
}

thread_local!(static STATE: RefCell<State> = RefCell::default());

pub fn set_zones(z: Vec<Zone>) {
    STATE.with_borrow_mut(|s| s.zones = z);
}

pub fn carry() -> Option<Carry> {
    STATE.with_borrow(|s| s.carry.clone())
}

/// Ícone sob um ponto da tela.
fn zone(zones: &[Zone], x: i32, y: i32) -> Option<&Zone> {
    zones.iter().find(|z| x >= z.x.0 && x < z.x.1 && y >= z.top)
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    tell: fn(HWND, Notice),
    /// Desenha a imagem que o Explorador arrasta; sem ele, ela sumiria em cima do Dock
    helper: Option<IDropTargetHelper>,
}

/// Aceita arrastos numa janela. A linha de execução precisa ter o OLE ligado.
pub fn accept(hwnd: HWND, tell: fn(HWND, Notice)) -> Result<()> {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let t: IDropTarget = Target { hwnd, tell, helper }.into();
        RegisterDragDrop(hwnd, &t)
    }
}

pub fn refuse(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

/// Tudo que veio no arrasto, como fixados do Dock. Serve para arquivos, pastas, programas e itens do sistema.
fn pins_of(data: &IDataObject) -> Vec<Pin> {
    let read = || -> Result<Vec<String>> {
        unsafe {
            let all: IShellItemArray = SHCreateShellItemArrayFromDataObject(data)?;
            let mut v = vec![];
            for i in 0..all.GetCount()?.min(30) {
                let name = all.GetItemAt(i)?.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)?;
                let s = name.to_string().unwrap_or_default();
                CoTaskMemFree(Some(name.0 as _));
                v.push(if s.starts_with("::") { format!("shell:{s}") } else { s });
            }
            Ok(v)
        }
    };
    read().unwrap_or_default().iter().filter(|p| !p.is_empty()).map(|p| crate::apps::pin_from(p)).collect()
}

/// O alvo que o Windows dá para um arquivo, uma pasta ou a Lixeira.
fn shell_target(path: &str) -> Option<IDropTarget> {
    unsafe { crate::apps::item(path).ok()?.BindToHandler::<_, IDropTarget>(None, &BHID_SFUIObject).ok() }
}

impl Target {
    /// Escolhe quem recebe neste ponto e devolve o efeito que o Windows deve mostrar no ponteiro.
    fn over(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, allowed: DROPEFFECT) -> DROPEFFECT {
        let (data, hit, now, refused, pins) = STATE.with_borrow(|s| {
            let hit = zone(&s.zones, pt.x, pt.y).cloned();
            (s.data.clone(), hit, s.into.clone(), s.refused.clone(), s.carry.as_ref().map(|c| c.pins.clone()).unwrap_or_default())
        });
        let Some(data) = data else { return DROPEFFECT_NONE };
        let mut effect = allowed;
        let mut into = now;
        if into.as_ref().map(|i| &i.0) != hit.as_ref().map(|h| &h.id) {
            if let Some((_, old, _)) = into.take() {
                unsafe {
                    let _ = old.DragLeave();
                }
            }
            // Um ícone não recebe a si mesmo, e quem já recusou não é perguntado a cada passo
            let ask = hit.as_ref().filter(|h| refused.as_ref() != Some(&h.id) && !pins.iter().any(|p| p.id == h.id));
            if let Some(h) = ask {
                if let Some(t) = shell_target(&h.target) {
                    let ok = unsafe { t.DragEnter(&data, keys, *pt, &mut effect) }.is_ok();
                    if ok && effect != DROPEFFECT_NONE {
                        into = Some((h.id.clone(), t, effect));
                    } else {
                        unsafe {
                            let _ = t.DragLeave();
                        }
                    }
                }
            }
        } else if let Some((_, t, e)) = &mut into {
            unsafe {
                let _ = t.DragOver(keys, *pt, &mut effect);
            }
            *e = effect;
        }
        let fixed = !pins.is_empty();
        STATE.with_borrow_mut(|s| {
            s.refused = if into.is_none() { hit.map(|h| h.id) } else { None };
            s.carry = Some(Carry { x: pt.x, into: into.as_ref().map(|i| i.0.clone()), pins });
            s.into = into.clone();
        });
        (self.tell)(self.hwnd, Notice::Over);
        match into {
            Some((_, _, e)) => e,
            // Fixar não mexe no arquivo; mostra o que quem arrasta aceitar
            None if fixed => [DROPEFFECT_LINK, DROPEFFECT_COPY, DROPEFFECT_MOVE].into_iter().find(|e| allowed.contains(*e)).unwrap_or(DROPEFFECT_NONE),
            None => DROPEFFECT_NONE,
        }
    }

    fn end(&self) {
        STATE.with_borrow_mut(|s| (s.data, s.into, s.refused) = (None, None, None));
    }
}

fn point(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        STATE.with_borrow_mut(|s| {
            (s.data, s.into, s.refused) = (Some(d.clone()), None, None);
            s.carry = Some(Carry::default());
        });
        let pins = pins_of(d);
        STATE.with_borrow_mut(|s| s.carry = Some(Carry { pins, ..Default::default() }));
        unsafe {
            *effect = self.over(keys, pt, *effect);
            if let Some(h) = &self.helper {
                let _ = h.DragEnter(self.hwnd, d, &point(pt), *effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *effect = self.over(keys, pt, *effect);
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&point(pt), *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        let old = STATE.with_borrow_mut(|s| {
            s.carry = None;
            s.into.take()
        });
        unsafe {
            if let Some((_, t, _)) = old {
                let _ = t.DragLeave();
            }
            if let Some(h) = &self.helper {
                let _ = h.DragLeave();
            }
        }
        self.end();
        (self.tell)(self.hwnd, Notice::Gone);
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let allowed = *effect;
            *effect = self.over(keys, pt, allowed);
            let d = data.ok()?;
            if let Some(h) = &self.helper {
                let _ = h.Drop(d, &point(pt), *effect);
            }
            let into = STATE.with_borrow_mut(|s| s.into.take());
            self.end();
            // Avisa antes: a entrega pode abrir uma pergunta do Windows e demorar
            (self.tell)(self.hwnd, Notice::Landed);
            if let Some((_, t, _)) = into {
                *effect = allowed;
                let _ = AllowSetForegroundWindow();
                crate::apps::renew_env();
                t.Drop(d, keys, *pt, effect)?;
            }
        }
        Ok(())
    }
}

/// O programa que vai abrir o arquivo pode vir para a frente.
#[allow(non_snake_case)]
unsafe fn AllowSetForegroundWindow() -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    unsafe { AllowSetForegroundWindow(ASFW_ANY) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miolo_do_icone_recebe_e_o_vao_nao() {
        let z = |id: &str, a, b| Zone { id: id.into(), target: String::new(), x: (a, b), top: 1000 };
        let all = [z("a", 110, 140), z("b", 160, 190)];
        assert_eq!(zone(&all, 120, 1020).map(|z| &*z.id), Some("a"));
        assert_eq!(zone(&all, 150, 1020), None);
        assert_eq!(zone(&all, 120, 900), None);
    }
}
