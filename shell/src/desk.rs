//! Ícones da área de trabalho: ficam onde a pessoa os pôs, e os nomes podem ser escondidos.
//! O Windows empurra os ícones sempre que a área livre da tela muda: ao ligar a barra do topo, ao reservar
//! lugar para o Dock, ou quando um jogo troca a resolução. Aqui cada tamanho de área tem a sua arrumação.
use crate::config::{diary, folder, write};
use std::collections::HashMap;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

type Spots = HashMap<String, (i32, i32)>;
/// Esquerda, topo, direita e base da área livre
type Area = (i32, i32, i32, i32);
/// Uma arrumação vale para uma área e um tamanho de ícone
type Key = (Area, i32);

/// O que a pessoa escolheu para os ícones.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub labels: bool,
    /// Lado do ícone; 0 é o que o Windows já usa
    pub size: i32,
}

/// Batida do relógio, e quantas batidas a área precisa ficar igual para o Windows ter terminado de empurrar.
const BEAT: Duration = Duration::from_millis(1500);
const CALM: u32 = 2;

enum Order {
    Look(Look),
    /// Há um jogo na tela: não mexe em nada
    Pause(bool),
    Quit,
}

pub struct Desk {
    orders: Sender<Order>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Desk {
    pub fn new(look: Look) -> Self {
        let (orders, inbox) = channel();
        if crate::testing() {
            // Nos testes a área de trabalho é da pessoa
            return Desk { orders, thread: None };
        }
        let thread = std::thread::spawn(move || {
            crate::apps::with_com(|| {
                let (all, own) = load();
                let mut k = Keeper::new(all);
                let (mut look, mut pause) = (look, false);
                // Tamanho que o Windows usava antes de a pessoa escolher outro
                let mut own = own;
                loop {
                    match inbox.recv_timeout(BEAT) {
                        Ok(Order::Look(l)) => look = l,
                        Ok(Order::Pause(on)) => pause = on,
                        Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    if pause {
                        continue;
                    }
                    // O Explorador reiniciado esquece
                    show_labels(look.labels);
                    let Some(view) = view() else { continue };
                    let size = resize(&view, look.size, &mut own, &k.all);
                    let Some(now) = read(&view) else { continue };
                    let grid = spacing(&view, size);
                    match k.beat((area(), size), grid, &now) {
                        Step::None => {}
                        Step::Save => save(&k.all, own),
                        Step::Put(want) => {
                            diary(&format!("área de trabalho: pondo {} ícones no lugar", want.len()));
                            put(&view, &want, grid);
                            save(&k.all, own);
                        }
                    }
                }
                show_labels(true);
            })
        });
        Desk { orders, thread: Some(thread) }
    }

    pub fn look(&self, l: Look) {
        let _ = self.orders.send(Order::Look(l));
    }

    pub fn pause(&self, on: bool) {
        let _ = self.orders.send(Order::Pause(on));
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(PartialEq, Debug)]
enum Step {
    None,
    Save,
    /// Só os que estão fora do lugar
    Put(Spots),
}

/// Distância entre os ícones e o lado de cada um.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Grid {
    x: i32,
    y: i32,
    size: i32,
}

impl Grid {
    /// Coluna e linha de um ponto.
    fn cell(&self, p: (i32, i32), a: Area) -> (i32, i32) {
        let near = |v: i32, step: i32| (v + step / 2).div_euclid(step);
        (near(p.0 - a.0 - (self.x - self.size) / 2, self.x), near(p.1 - a.1 - 2, self.y))
    }

    fn spot(&self, c: (i32, i32), a: Area) -> (i32, i32) {
        (a.0 + (self.x - self.size) / 2 + c.0 * self.x, a.1 + 2 + c.1 * self.y)
    }

    /// Quantas colunas e linhas cabem.
    fn count(&self, a: Area) -> (i32, i32) {
        (((a.2 - a.0) / self.x).max(1), ((a.3 - a.1) / self.y).max(1))
    }
}

/// Leva uma arrumação para ícones de outro tamanho. Quem estava perto de um canto continua perto dele.
fn regrid(spots: &Spots, a: Area, from: Grid, to: Grid) -> Spots {
    let (old, new) = (from.count(a), to.count(a));
    let side = |c: i32, old: i32, new: i32| if c < (old + 1) / 2 { c } else { new - (old - c) }.clamp(0, new - 1);
    let mut order: Vec<(&String, (i32, i32))> = spots.iter().map(|(n, p)| (n, from.cell(*p, a))).collect();
    order.sort_by_key(|(n, c)| (c.1, c.0, (*n).clone()));
    let mut taken = std::collections::HashSet::new();
    let mut out = Spots::new();
    for (n, c) in order {
        let want = (side(c.0, old.0, new.0), side(c.1, old.1, new.1));
        // Ocupado: a vaga mais perto
        let all = (0..new.0).flat_map(|x| (0..new.1).map(move |y| (x, y)));
        let Some(at) = all.filter(|c| !taken.contains(c)).min_by_key(|c| ((c.0 - want.0).pow(2) + (c.1 - want.1).pow(2), c.1, c.0)) else { continue };
        taken.insert(at);
        out.insert(n.clone(), to.spot(at, a));
    }
    out
}

/// Decide se uma mudança foi da pessoa, que vale guardar, ou do Windows, que vale desfazer.
struct Keeper {
    all: HashMap<Key, Spots>,
    key: Option<Key>,
    /// Arrumação valendo antes de algo mudar, com a área e a grade dela
    good: Spots,
    was: Option<(Area, Grid)>,
    calm: u32,
}

impl Keeper {
    fn new(all: HashMap<Key, Spots>) -> Self {
        Keeper { all, key: None, good: HashMap::new(), was: None, calm: 0 }
    }

    /// Guarda as posições de agora, sem esquecer a de quem não está à vista.
    fn keep(&mut self, key: Key, now: &Spots) {
        self.good.extend(now.clone());
        self.all.insert(key, self.good.clone());
    }

    fn beat(&mut self, key: Key, grid: Grid, now: &Spots) -> Step {
        if self.key != Some(key) {
            (self.key, self.calm) = (Some(key), 0);
            return Step::None;
        }
        let area = key.0;
        self.calm += 1;
        if self.calm < CALM {
            return Step::None;
        }
        if self.calm == CALM {
            // Situação nova: vale a arrumação que ela já teve ou, na primeira vez, a de antes, no que couber
            let moved = || match self.was {
                Some((a, g)) if g.size != grid.size => regrid(&self.good, a, g, grid),
                _ => self.good.clone(),
            };
            let known = self.all.get(&key).cloned().unwrap_or_else(moved);
            let fits = |p: &(i32, i32)| p.0 >= area.0 && p.1 >= area.1 && p.0 + grid.size <= area.2 && p.1 + grid.size <= area.3;
            let want: Spots = known.iter().filter(|(n, p)| fits(p) && now.get(*n).is_some_and(|q| q != *p)).map(|(n, p)| (n.clone(), *p)).collect();
            let mut full = now.clone();
            full.extend(want.clone());
            (self.good, self.was) = (full.clone(), Some((area, grid)));
            let same = self.all.insert(key, full.clone()).is_some_and(|old| old == full);
            return if !want.is_empty() { Step::Put(want) } else if same { Step::None } else { Step::Save };
        }
        // Um ícone que sumiu não conta: a lista pode estar se recarregando
        let differs = now.iter().any(|(n, p)| self.good.get(n) != Some(p));
        if self.calm == CALM + 1 && differs {
            // O Windows ajusta à grade o que acabou de ser posto; isso não foi a pessoa
            self.keep(key, now);
            return Step::Save;
        }
        // Tudo quieto: foi a pessoa que mexeu
        if differs && self.calm > CALM + 1 {
            // As de outros tamanhos ficaram velhas: serão refeitas a partir desta
            self.all.retain(|k, _| k.1 == key.1);
            self.keep(key, now);
            return Step::Save;
        }
        Step::None
    }
}

fn path() -> std::path::PathBuf {
    folder().join("area-de-trabalho.txt")
}

fn text(all: &HashMap<Key, Spots>, own: i32) -> String {
    let mut keys: Vec<_> = all.iter().collect();
    keys.sort_by_key(|a| *a.0);
    let mut s = if own > 0 { format!("tamanho={own}\n") } else { String::new() };
    for (((l, t, r, b), size), spots) in keys {
        s += &format!("area={l},{t},{r},{b},{size}\n");
        let mut v: Vec<_> = spots.iter().collect();
        v.sort_by_key(|i| (i.1, i.0));
        v.iter().for_each(|(n, (x, y))| s += &format!("{x}|{y}|{n}\n"));
    }
    s
}

/// As arrumações e o tamanho que o Windows usava, 0 quando nunca foi trocado.
fn parse(s: &str) -> (HashMap<Key, Spots>, i32) {
    let mut all: HashMap<Key, Spots> = HashMap::new();
    let (mut at, mut own) = (None, 0);
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("tamanho=") {
            own = v.parse().unwrap_or(0);
        } else if let Some(a) = l.strip_prefix("area=") {
            let n: Vec<i32> = a.split(',').filter_map(|v| v.parse().ok()).collect();
            // A primeira versão não anotava o tamanho, que era sempre o pequeno
            at = (n.len() == 4 || n.len() == 5).then(|| ((n[0], n[1], n[2], n[3]), n.get(4).copied().unwrap_or(32)));
        } else if let Some(a) = at {
            let mut p = l.splitn(3, '|');
            let (x, y, n) = (p.next().and_then(|v| v.parse().ok()), p.next().and_then(|v| v.parse().ok()), p.next());
            if let (Some(x), Some(y), Some(n)) = (x, y, n) {
                all.entry(a).or_default().insert(n.into(), (x, y));
            }
        }
    }
    (all, own)
}

fn load() -> (HashMap<Key, Spots>, i32) {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

fn save(all: &HashMap<Key, Spots>, own: i32) {
    write(&path(), &text(all, own));
}

/// Põe os ícones no tamanho pedido e devolve o que está valendo.
fn resize(view: &IFolderView, want: i32, own: &mut i32, all: &HashMap<Key, Spots>) -> i32 {
    let Ok(v) = view.cast::<IFolderView2>() else { return 32 };
    let (mut mode, mut size) = (FOLDERVIEWMODE::default(), 0);
    if unsafe { v.GetViewModeAndIconSize(&mut mode, &mut size) }.is_err() {
        return 32;
    }
    // Sem escolha: só mexe se foi o Prism que mudou antes
    let to = if want > 0 { want } else if *own > 0 { *own } else { size };
    if to != size {
        if *own == 0 {
            *own = size;
        }
        diary(&format!("área de trabalho: ícones de {size} para {to}"));
        unsafe {
            let _ = v.SetViewModeAndIconSize(FVM_ICON, to);
        }
        save(all, *own);
    }
    if want == 0 && to != 0 && *own == to {
        // Voltou ao do Windows: daqui em diante a pessoa pode mudar por lá
        *own = 0;
    }
    to
}

fn spacing(view: &IFolderView, size: i32) -> Grid {
    let mut p = POINT::default();
    let ok = unsafe { view.GetSpacing(&mut p) }.is_ok() && p.x > 0 && p.y > 0;
    if ok { Grid { x: p.x, y: p.y, size } } else { Grid { x: size + 44, y: size + 50, size } }
}

fn area() -> Area {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    (r.left, r.top, r.right, r.bottom)
}

fn view() -> Option<IFolderView> {
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let (empty, mut h) = (VARIANT::default(), 0);
        let desk = all.FindWindowSW(&VARIANT::from(0i32), &empty, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?;
        let browser: IShellBrowser = desk.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok()?;
        browser.QueryActiveShellView().ok()?.cast().ok()
    }
}

/// Passa por cada ícone, com o nome que o identifica.
fn each(view: &IFolderView, mut f: impl FnMut(&str, *mut ITEMIDLIST)) -> Option<()> {
    unsafe {
        let shell: IShellFolder = view.GetFolder().ok()?;
        for i in 0..view.ItemCount(SVGIO_ALLVIEW).ok()? {
            let Ok(id) = view.Item(i) else { continue };
            let mut r = STRRET::default();
            let mut name = windows::core::PWSTR::null();
            if shell.GetDisplayNameOf(id, SHGDNF(SHGDN_FORPARSING.0 | SHGDN_INFOLDER.0), &mut r).is_ok() && StrRetToStrW(&mut r, Some(id), &mut name).is_ok() {
                f(&name.to_string().unwrap_or_default(), id);
                CoTaskMemFree(Some(name.0 as _));
            }
            CoTaskMemFree(Some(id as _));
        }
    }
    Some(())
}

fn read(view: &IFolderView) -> Option<Spots> {
    let mut all = HashMap::new();
    each(view, |n, id| {
        if let Ok(p) = unsafe { view.GetItemPosition(id) } {
            all.insert(n.to_string(), (p.x, p.y));
        }
    })?;
    (!all.is_empty()).then_some(all)
}

/// Um ícone posto num lugar ocupado empurra o outro: primeiro saem todos, depois cada um vai para o seu.
fn put(view: &IFolderView, want: &Spots, g: Grid) {
    let mut away = 0;
    let (_, _, right, _) = area();
    for out in [true, false] {
        each(view, |n, id| {
            let Some(p) = want.get(n) else { return };
            let to = if out {
                away += 1;
                POINT { x: right / 2 + (away % 6) * g.x, y: 2 + (away / 6) * g.y }
            } else {
                POINT { x: p.0, y: p.1 }
            };
            let id = id as *const ITEMIDLIST;
            unsafe {
                let _ = view.SelectAndPositionItems(1, &id, Some(&to), SVSI_POSITIONITEM.0 as u32);
            }
        });
    }
}

/// A lista de ícones da área de trabalho.
fn icons() -> Option<HWND> {
    unsafe {
        let mut found = None;
        let mut try_in = |top: HWND| {
            if let Ok(v) = FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None) {
                found = FindWindowExW(Some(v), None, w!("SysListView32"), None).ok();
            }
            found.is_some()
        };
        if FindWindowW(w!("Progman"), None).is_ok_and(&mut try_in) {
            return found;
        }
        // Com papel de parede animado, os ícones ficam numa destas
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, w!("WorkerW"), PCWSTR::null()) {
            if try_in(h) {
                return found;
            }
            last = Some(h);
        }
        None
    }
}

fn show_labels(on: bool) {
    const SET: u32 = 0x1036; // LVM_SETEXTENDEDLISTVIEWSTYLE
    const GET: u32 = 0x1037;
    const HIDE: usize = 0x20000; // LVS_EX_HIDELABELS
    let Some(h) = icons() else { return };
    let ask = |msg, wp: usize, lp: usize| {
        let mut r = 0usize;
        unsafe { SendMessageTimeoutW(h, msg, WPARAM(wp), LPARAM(lp as isize), SMTO_ABORTIFHUNG, 500, Some(&mut r)) };
        r
    };
    if (ask(GET, 0, 0) & HIDE == 0) != on {
        ask(SET, HIDE, if on { 0 } else { HIDE });
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Key = ((0, 0, 1920, 1080), 32);
    const BAR: Key = ((0, 28, 1920, 1080), 32);
    const SMALL: Grid = Grid { x: 76, y: 82, size: 32 };

    fn spots(v: &[(&str, i32, i32)]) -> Spots {
        v.iter().map(|(n, x, y)| (n.to_string(), (*x, *y))).collect()
    }

    fn calm(k: &mut Keeper, a: Key, g: Grid, s: &Spots) -> Step {
        assert_eq!(k.beat(a, g, s), Step::None);
        assert_eq!(k.beat(a, g, s), Step::None);
        k.beat(a, g, s)
    }

    #[test]
    fn a_barra_do_topo_nao_bagunca_mais() {
        let mut k = Keeper::new(HashMap::new());
        let mine = spots(&[("a", 22, 2), ("b", 22, 84), ("c", 174, 2)]);
        assert_eq!(calm(&mut k, FULL, SMALL, &mine), Step::Save);
        // Liga a barra: o Windows empurra. O que cabe volta, o que ficaria embaixo da barra não
        let pushed = spots(&[("a", 22, 30), ("b", 22, 112), ("c", 174, 30)]);
        assert_eq!(calm(&mut k, BAR, SMALL, &pushed), Step::Put(spots(&[("b", 22, 84)])));
        // Desliga: volta exatamente ao que era
        assert_eq!(calm(&mut k, FULL, SMALL, &pushed), Step::Put(mine.clone()));
        for _ in 0..5 {
            assert_eq!(k.beat(FULL, SMALL, &mine), Step::None);
        }
    }

    #[test]
    fn o_que_a_pessoa_move_fica() {
        let mut k = Keeper::new(HashMap::new());
        let a = spots(&[("a", 22, 2)]);
        calm(&mut k, FULL, SMALL, &a);
        k.beat(FULL, SMALL, &a);
        // Um ajuste do Windows logo depois de pôr no lugar não apaga as arrumações dos outros tamanhos
        let b = spots(&[("a", 98, 166), ("novo", 22, 2)]);
        assert_eq!(k.beat(FULL, SMALL, &b), Step::Save);
        assert_eq!(k.all[&FULL], b);
        // Um jogo mudou a resolução e voltou, e o Windows espremeu os ícones
        k.beat(((0, 0, 1280, 960), 32), SMALL, &a);
        let squeezed = spots(&[("a", 22, 2), ("novo", 22, 84)]);
        assert_eq!(calm(&mut k, FULL, SMALL, &squeezed), Step::Put(b));
    }

    #[test]
    fn outro_tamanho_mantem_os_cantos() {
        // Um quadradinho em cada canto, como numa área de trabalho arrumada
        let mine = spots(&[("a", 22, 2), ("b", 98, 2), ("c", 22, 84), ("d", 1846, 2), ("e", 22, 904), ("f", 1846, 904), ("g", 1770, 822)]);
        let big = Grid { x: 116, y: 130, size: 72 };
        let there = regrid(&mine, FULL.0, SMALL, big);
        let cell = |n: &str| big.cell(there[n], FULL.0);
        let (cols, rows) = big.count(FULL.0);
        assert_eq!((cell("a"), cell("b"), cell("c")), ((0, 0), (1, 0), (0, 1)));
        assert_eq!((cell("d"), cell("e")), ((cols - 1, 0), (0, rows - 2)));
        assert_eq!((cell("f"), cell("g")), ((cols - 1, rows - 2), (cols - 2, rows - 3)));
        // E de volta ao pequeno fica exatamente como era
        assert_eq!(regrid(&there, FULL.0, big, SMALL), mine);
        let mut k = Keeper::new(HashMap::new());
        calm(&mut k, FULL, SMALL, &mine);
        let key = (FULL.0, 72);
        let want: Spots = there.clone().into_iter().filter(|(n, p)| mine[n] != *p).collect();
        assert_eq!(calm(&mut k, key, big, &mine), Step::Put(want));
        // O Windows pôs um deles um ponto para o lado: a arrumação do tamanho pequeno continua valendo
        let mut near = there.clone();
        near.get_mut("d").unwrap().0 -= 1;
        assert_eq!(k.beat(key, big, &near), Step::Save);
        assert_eq!(k.beat(key, big, &near), Step::None);
        assert_eq!(calm(&mut k, FULL, SMALL, &near), Step::Put(mine.clone().into_iter().filter(|(n, p)| near[n] != *p).collect()));
    }

    #[test]
    fn ninguem_se_perde_num_tamanho_maior() {
        let many: Spots = (0..200).map(|i| (format!("{i}"), SMALL.spot((i / 13, i % 13), FULL.0))).collect();
        let there = regrid(&many, FULL.0, SMALL, Grid { x: 100, y: 110, size: 60 });
        let places: std::collections::HashSet<_> = there.values().collect();
        assert_eq!((there.len(), places.len()), (19 * 9, 19 * 9));
    }

    #[test]
    fn vai_e_volta() {
        let all = HashMap::from([(FULL, spots(&[("::{645FF040}", 22, 2), ("um|dois.lnk", 98, 84)])), (BAR, spots(&[(";", 1846, 30)]))]);
        assert_eq!(parse(&text(&all, 48)), (all, 48));
        assert!(parse("lixo\n1|2|x\narea=1,2\n3|4|y").0.is_empty());
        assert_eq!(parse("area=0,0,1920,1080\n22|2|a").0[&FULL], spots(&[("a", 22, 2)]));
    }
}
