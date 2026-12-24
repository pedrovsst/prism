//! Tarefas e notas, salvas em ~/.island/notas.json.
use crate::config::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: u64,
    pub text: String,
    /// Segundos desde 1970
    pub edited: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    notes: Vec<Note>,
    tasks: Vec<Task>,
}

pub struct Notes {
    data: Data,
    save_at: Option<Instant>,
    /// Última nota apagada, para desfazer
    pub trash: Option<Note>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Notes {
    pub fn load() -> Self {
        Self { data: load_json("notas.json"), save_at: None, trash: None }
    }

    pub fn notes(&self) -> &[Note] {
        &self.data.notes
    }

    pub fn tasks(&self) -> &[Task] {
        &self.data.tasks
    }

    fn new_id(&self) -> u64 {
        let used = self.data.notes.iter().map(|n| n.id).chain(self.data.tasks.iter().map(|t| t.id));
        used.max().unwrap_or(0).max(now()) + 1
    }

    /// Espera o usuário parar de digitar antes de gravar.
    fn touch(&mut self) {
        self.save_at = Some(Instant::now() + std::time::Duration::from_millis(600));
    }

    pub fn save_if_due(&mut self, force: bool) {
        if self.save_at.is_some_and(|t| force || t <= Instant::now()) {
            self.save_at = None;
            save_json("notas.json", &self.data);
        }
    }

    pub fn dirty(&self) -> bool {
        self.save_at.is_some()
    }

    pub fn add_note(&mut self) -> u64 {
        let id = self.new_id();
        self.data.notes.insert(0, Note { id, text: String::new(), edited: now() });
        self.touch();
        id
    }

    pub fn note_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.data.notes.iter_mut().find(|n| n.id == id)
    }

    /// Marca a nota como mexida e a leva para o topo.
    pub fn edited(&mut self, id: u64) {
        if let Some(i) = self.data.notes.iter().position(|n| n.id == id) {
            let mut n = self.data.notes.remove(i);
            n.edited = now();
            self.data.notes.insert(0, n);
        }
        self.touch();
    }

    pub fn delete_note(&mut self, id: u64) {
        if let Some(i) = self.data.notes.iter().position(|n| n.id == id) {
            self.trash = Some(self.data.notes.remove(i)).filter(|n| !n.text.trim().is_empty());
            self.touch();
        }
    }

    pub fn undo(&mut self) -> Option<u64> {
        let n = self.trash.take()?;
        let id = n.id;
        self.data.notes.insert(0, n);
        self.touch();
        Some(id)
    }

    pub fn add_task(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            let id = self.new_id();
            self.data.tasks.insert(0, Task { id, text: text.into(), done: false });
            self.touch();
        }
    }

    pub fn toggle_task(&mut self, id: u64) {
        if let Some(t) = self.data.tasks.iter_mut().find(|t| t.id == id) {
            t.done = !t.done;
        }
        self.data.tasks.sort_by_key(|t| t.done); // feitas vão para o fim
        self.touch();
    }

    pub fn delete_task(&mut self, id: u64) {
        self.data.tasks.retain(|t| t.id != id);
        self.touch();
    }

    pub fn clear_done(&mut self) {
        self.data.tasks.retain(|t| !t.done);
        self.touch();
    }

    #[cfg(debug_assertions)]
    pub fn demo(&mut self) {
        let task = |id, text: &str, done| Task { id, text: text.into(), done };
        self.data.tasks = vec![task(1, "Terminar a apresentação", false), task(2, "Comprar café", false), task(3, "Responder o Rafa", true)];
        let note = |id, text: &str| Note { id, text: text.into(), edited: now() };
        self.data.notes = vec![note(4, "Ideias para o vídeo\n\n- abertura com a ilha\n- mostrar o vidro mudando\n- fechar com a música"), note(5, "Lista de livros\nO Hobbit"), note(6, "Receita do pão de queijo")];
        self.save_at = None;
    }
}

/// Primeira linha com texto, usada como título.
pub fn heading(text: &str) -> &str {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Nota vazia")
}

/// "agora", "há 5 min", "há 3 h", "há 2 dias".
pub fn ago(secs: u64) -> String {
    match secs {
        0..60 => "agora".into(),
        60..3600 => format!("há {} min", secs / 60),
        3600..86400 => format!("há {} h", secs / 3600),
        86400..172800 => "ontem".into(),
        _ => format!("há {} dias", secs / 86400),
    }
}

impl Note {
    pub fn age(&self) -> String {
        ago(now().saturating_sub(self.edited))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Notes {
        Notes { data: Data::default(), save_at: None, trash: None }
    }

    #[test]
    fn edited_notes_go_first_and_deletes_can_be_undone() {
        let mut n = empty();
        let a = n.add_note();
        let b = n.add_note();
        assert_ne!(a, b);
        n.note_mut(a).unwrap().text = "Título\ncorpo".into();
        n.edited(a);
        assert_eq!(heading(&n.notes()[0].text), "Título");
        n.delete_note(a);
        assert_eq!(n.notes().len(), 1);
        assert_eq!(n.undo(), Some(a));
        assert_eq!(n.notes().len(), 2);
    }

    #[test]
    fn done_tasks_sink() {
        let mut n = empty();
        for t in ["um", " ", "dois"] {
            n.add_task(t);
        }
        assert_eq!(n.tasks().len(), 2);
        let first = n.tasks()[0].id;
        n.toggle_task(first);
        assert_eq!(n.tasks()[1].id, first);
        n.clear_done();
        assert_eq!(n.tasks().len(), 1);
    }

    #[test]
    fn readable_ages() {
        assert_eq!(ago(5), "agora");
        assert_eq!(ago(300), "há 5 min");
        assert_eq!(ago(90000), "ontem");
        assert_eq!(ago(200000), "há 2 dias");
    }
}
