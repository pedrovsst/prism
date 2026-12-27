//! O vidro líquido, calculado no processador: copia o que está atrás, desfoca e entorta a imagem na borda.
//! As cores aqui são `0xAARRGGBB` com alfa pré-multiplicado, o formato que o Windows usa.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub tint: [f32; 3],
    /// Quanto a cor cobre o fundo
    pub cover: f32,
    /// Separação de cores na borda, como num prisma
    pub chroma: f32,
    pub saturation: f32,
    /// Quanto a imagem entorta na borda, em larguras dela
    pub bend: f32,
    /// Força da linha de luz do contorno
    pub rim: f32,
}

const fn style(tint: [f32; 3], cover: f32, chroma: f32, saturation: f32) -> Style {
    Style { tint, cover, chroma, saturation, bend: 1.5, rim: 1.0 }
}

/// Temas prontos. A ordem não muda: o número de cada um fica salvo nas configurações.
pub const STYLES: [(&str, Style); 9] = [
    ("Liquid Glass", style([236.0, 240.0, 248.0], 0.16, 0.12, 1.35)),
    ("Escuro", style([20.0, 20.0, 26.0], 0.50, 0.10, 1.25)),
    ("Gelo", style([248.0, 250.0, 255.0], 0.58, 0.08, 1.20)),
    ("Prisma", style([120.0, 92.0, 214.0], 0.24, 0.42, 1.55)),
    ("Cristal", style([255.0, 255.0, 255.0], 0.04, 0.20, 1.15)),
    ("Meia-noite", style([14.0, 22.0, 58.0], 0.55, 0.14, 1.30)),
    ("Oceano", style([10.0, 110.0, 140.0], 0.36, 0.16, 1.40)),
    ("Rosé", style([224.0, 96.0, 140.0], 0.30, 0.18, 1.35)),
    ("Preto", style([6.0, 6.0, 8.0], 0.86, 0.06, 1.00)),
];

/// Vidro dos menus: mais coberto, porque há texto para ler. Puxa um pouco para a cor do tema.
pub fn panel(s: &Style) -> Style {
    let deep = s.tint.map(|v| v * 0.16);
    Style { tint: std::array::from_fn(|i| 16.0 + deep[i]), cover: 0.68, saturation: 1.45, ..*s }
}

/// Imagem na memória, para desenhar em cima.
pub struct Canvas<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    /// Só desenha entre estas duas linhas
    pub clip: Option<(i32, i32)>,
}

impl Canvas<'_> {
    /// Linhas onde é permitido desenhar.
    pub fn rows(&self) -> (i32, i32) {
        self.clip.map_or((0, self.h), |(a, b)| (a.clamp(0, self.h), b.clamp(0, self.h)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

fn split(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}

fn pack(c: [f32; 3], a: f32) -> u32 {
    let k = |v: f32| (v.clamp(0.0, 255.0) * a + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | k(c[0]) << 16 | k(c[1]) << 8 | k(c[2])
}

/// Põe uma cor pré-multiplicada por cima, com uma transparência a mais.
pub fn over(dst: &mut u32, src: u32, alpha: f32) {
    let a = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let sa = (src >> 24) * a >> 8;
    if sa == 0 {
        return;
    }
    let inv = 255 - sa;
    let d = *dst;
    let ch = |s: u32| ((src >> s & 255) * a >> 8) + ((d >> s & 255) * inv + 127) / 255;
    *dst = ch(24).min(255) << 24 | ch(16).min(255) << 16 | ch(8).min(255) << 8 | ch(0).min(255);
}

pub fn premul(rgb: u32, a: f32) -> u32 {
    pack(split(rgb), a)
}

/// O que está atrás do vidro: a imagem nítida e uma versão desfocada, quatro vezes menor.
#[derive(Clone)]
pub struct Backdrop {
    /// Força do desfoque
    pub radius: i32,
    pub w: i32,
    pub h: i32,
    sharp: Vec<u32>,
    bw: i32,
    bh: i32,
    blur: Vec<u32>,
    tmp: Vec<u32>,
    /// Desfoque da última vez que valeu a pena redesenhar
    seen: Vec<u32>,
}

impl Default for Backdrop {
    fn default() -> Self {
        Backdrop { radius: 3, w: 0, h: 0, sharp: vec![], bw: 0, bh: 0, blur: vec![], tmp: vec![], seen: vec![] }
    }
}

/// Diferença de cor (de 0 a 255) que o olho não nota atrás do vidro
const UNSEEN: u32 = 3;

const SHRINK: i32 = 4;

impl Backdrop {
    /// Ainda sem imagem, com a força do desfoque.
    pub fn new(radius: i32) -> Self {
        Backdrop { radius, ..Default::default() }
    }

    /// Recebe uma captura nova. Devolve `false` se nada visível mudou nas linhas `rows`:
    /// um papel de parede animado muda sempre, mas quase nada disso passa pelo desfoque.
    pub fn update(&mut self, px: &[u32], w: i32, h: i32, rows: std::ops::Range<i32>) -> bool {
        let same_size = self.w == w && self.h == h;
        let part = (rows.start.clamp(0, h) * w) as usize..(rows.end.clamp(0, h) * w) as usize;
        if same_size && self.sharp[part.clone()] == px[part] {
            return false;
        }
        self.w = w;
        self.h = h;
        self.sharp.clear();
        self.sharp.extend_from_slice(px);
        self.shrink();
        for _ in 0..3 {
            box_blur(&self.blur, &mut self.tmp, self.bw, self.bh, self.radius.max(1));
            box_blur(&self.tmp, &mut self.blur, self.bh, self.bw, self.radius.max(1));
        }
        let row = |y: i32| (y.clamp(0, h) / SHRINK * self.bw) as usize;
        let part = row(rows.start)..row(rows.end + SHRINK - 1).min(self.blur.len());
        let far = |a: u32, b: u32| [16, 8, 0].iter().any(|s| (a >> s & 255).abs_diff(b >> s & 255) > UNSEEN);
        if same_size && self.seen.len() == self.blur.len() && !self.blur[part.clone()].iter().zip(&self.seen[part]).any(|(a, b)| far(*a, *b)) {
            return false;
        }
        self.seen.clone_from(&self.blur);
        true
    }

    /// A mesma imagem vista por uma janela que andou `dx` e `dy` e mudou de tamanho.
    pub fn moved(&self, dx: i32, dy: i32, w: i32, h: i32) -> Backdrop {
        let mut b = Backdrop { radius: self.radius, ..Default::default() };
        if !self.sharp.is_empty() {
            let mut px = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                let row = &self.sharp[((y + dy).clamp(0, self.h - 1) * self.w) as usize..][..self.w as usize];
                px.extend((0..w).map(|x| row[(x + dx).clamp(0, self.w - 1) as usize]));
            }
            b.update(&px, w, h, 0..h);
        }
        b
    }

    fn shrink(&mut self) {
        self.bw = (self.w + SHRINK - 1) / SHRINK;
        self.bh = (self.h + SHRINK - 1) / SHRINK;
        self.blur.clear();
        for by in 0..self.bh {
            for bx in 0..self.bw {
                let (mut s, mut n) = ([0u32; 3], 0);
                for y in by * SHRINK..((by + 1) * SHRINK).min(self.h) {
                    for x in bx * SHRINK..((bx + 1) * SHRINK).min(self.w) {
                        let c = self.sharp[(y * self.w + x) as usize];
                        s[0] += c >> 16 & 255;
                        s[1] += c >> 8 & 255;
                        s[2] += c & 255;
                        n += 1;
                    }
                }
                self.blur.push(s[0] / n << 16 | s[1] / n << 8 | s[2] / n);
            }
        }
        self.tmp.resize(self.blur.len(), 0);
    }

    fn blurred(&self, x: f32, y: f32) -> [f32; 3] {
        let k = 1.0 / SHRINK as f32;
        bilinear(&self.blur, self.bw, self.bh, x * k - 0.5, y * k - 0.5)
    }

    /// Um canal só (0 vermelho, 1 verde, 2 azul) da imagem desfocada.
    fn soft(&self, x: f32, y: f32, channel: usize) -> f32 {
        let k = 1.0 / SHRINK as f32;
        one(&self.blur, self.bw, self.bh, x * k - 0.5, y * k - 0.5, channel)
    }

    /// Um canal só da imagem nítida.
    fn crisp(&self, x: f32, y: f32, channel: usize) -> f32 {
        one(&self.sharp, self.w, self.h, x - 0.5, y - 0.5, channel)
    }

    /// A imagem desfocada já com a cor do tema.
    fn tinted(&self, style: &Style) -> Vec<[u32; 3]> {
        self.blur.iter().map(|c| tint(split(*c), style).map(|v| (v.clamp(0.0, 255.0) + 0.5) as u32)).collect()
    }

    /// Amplia um pedaço da linha `y` de `small`, a partir da coluna `from`. Mesma conta de `blurred`, com
    /// números inteiros: a imagem é quatro vezes menor, então as frações andam sempre de oitavo em oitavo.
    fn stretch(&self, small: &[[u32; 3]], y: i32, from: i32, line: &mut Vec<[u32; 3]>, out: &mut [u32]) {
        let (bw, bh) = (self.bw as usize, self.bh as usize);
        let split8 = |v: i32, n: usize| {
            let e = (2 * v - 3).clamp(0, (n as i32 - 1) * 8);
            ((e >> 3) as usize, (e & 7) as u32)
        };
        let (y0, fy) = split8(y, bh);
        let (up, down) = (&small[y0 * bw..][..bw], &small[(y0 + 1).min(bh - 1) * bw..][..bw]);
        line.clear();
        line.extend(up.iter().zip(down).map(|(a, b)| std::array::from_fn::<u32, 3, _>(|i| a[i] * (8 - fy) + b[i] * fy)));
        for (x, d) in (from..).zip(out) {
            let (x0, fx) = split8(x, bw);
            let (a, b) = (line[x0], line[(x0 + 1).min(bw - 1)]);
            let mix = |i: usize| (a[i] * (8 - fx) + b[i] * fx + 32) >> 6;
            *d = 0xff000000 | mix(0) << 16 | mix(1) << 8 | mix(2);
        }
    }

    /// Brilho médio de uma parte, de 0 a 1.
    pub fn luma(&self, r: Rect) -> f32 {
        let (mut s, mut n) = (0.0, 0.0);
        for i in 0..24 {
            let c = self.blurred(r.x + r.w * (i as f32 + 0.5) / 24.0, r.y + r.h * 0.5);
            s += (c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114) / 255.0;
            n += 1.0;
        }
        s / n
    }
}

/// Média móvel na horizontal, gravada deitada: duas chamadas seguidas borram nas duas direções.
fn box_blur(src: &[u32], dst: &mut [u32], w: i32, h: i32, r: i32) {
    let n = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[(y * w) as usize..((y + 1) * w) as usize];
        let at = |x: i32| row[x.clamp(0, w - 1) as usize];
        let mut s = [0u32; 3];
        for x in -r..=r {
            let c = at(x);
            s[0] += c >> 16 & 255;
            s[1] += c >> 8 & 255;
            s[2] += c & 255;
        }
        for x in 0..w {
            dst[(x * h + y) as usize] = s[0] / n << 16 | s[1] / n << 8 | s[2] / n;
            let (add, sub) = (at(x + r + 1), at(x - r));
            for (i, sh) in [16, 8, 0].into_iter().enumerate() {
                s[i] = s[i] + (add >> sh & 255) - (sub >> sh & 255);
            }
        }
    }
}

fn bilinear(px: &[u32], w: i32, h: i32, x: f32, y: f32) -> [f32; 3] {
    if px.is_empty() {
        return [90.0; 3]; // ainda sem captura
    }
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (x0, y0) = (x as i32, y as i32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: i32, y: i32| split(px[(y * w + x) as usize]);
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    std::array::from_fn(|i| {
        let t = a[i] + (b[i] - a[i]) * fx;
        let u = c[i] + (d[i] - c[i]) * fx;
        t + (u - t) * fy
    })
}

/// O mesmo que `bilinear`, para um canal só.
fn one(px: &[u32], w: i32, h: i32, x: f32, y: f32, channel: usize) -> f32 {
    if px.is_empty() {
        return 90.0;
    }
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (x0, y0) = (x as i32, y as i32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let shift = 16 - 8 * channel as u32;
    let at = |x: i32, y: i32| (px[(y * w + x) as usize] >> shift & 255) as f32;
    let t = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
    let u = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
    t + (u - t) * fy
}

/// Distância até a borda do retângulo arredondado (negativa dentro) e a direção para fora.
fn edge(r: Rect, radius: f32, x: f32, y: f32) -> (f32, f32, f32) {
    let (px, py) = (x - r.x - r.w / 2.0, y - r.y - r.h / 2.0);
    let (qx, qy) = (px.abs() - r.w / 2.0 + radius, py.abs() - r.h / 2.0 + radius);
    let (sx, sy) = (px.signum(), py.signum());
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt();
        (l - radius, sx * qx / l, sy * qy / l)
    } else if qx > qy {
        (qx - radius, sx, 0.0)
    } else {
        (qy - radius, 0.0, sy)
    }
}

/// Medidas de uma peça de vidro.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub r: Rect,
    pub radius: f32,
    /// Largura da borda curva
    pub bezel: f32,
    pub scale: f32,
    /// Força da sombra
    pub shadow: f32,
}

impl Shape {
    /// Até onde a sombra vai e quanto ela desce
    fn reach(&self) -> (f32, f32) {
        (14.0 * self.scale, 3.0 * self.scale)
    }

    /// Sombra de um ponto a `d` da borda (positivo fora), já como cor preta com transparência.
    fn shade(&self, d: f32) -> u32 {
        let t = (1.0 - d.max(0.0) / self.reach().0).max(0.0);
        premul(0, t * t * self.shadow)
    }

    /// Luz do contorno: linha fina e um halo, mais fortes conforme a direção da borda.
    fn light(&self, style: &Style, depth: f32, facing: f32) -> f32 {
        let line = (1.0 - (depth - 0.4 * self.scale).abs() / (1.1 * self.scale)).max(0.0);
        let halo = (1.0 - depth / (self.bezel * 0.6)).max(0.0);
        ((line * (0.20 + 0.45 * facing) + halo * halo * 0.10 * facing) * style.rim).min(1.0)
    }

    /// Quanto cada cor entorta a essa profundidade e quanto a imagem fica nítida.
    fn bent(&self, style: &Style, depth: f32) -> ([f32; 3], f32) {
        let t = 1.0 - depth / self.bezel;
        let bend = t * t * self.bezel * style.bend;
        (std::array::from_fn(|i| bend * (1.0 + style.chroma * (i as f32 - 1.0))), t * t * 0.75)
    }

    /// Um ponto, pela conta completa. Vale para qualquer lugar; os caminhos rápidos precisam dar o mesmo.
    fn pixel(&self, back: &Backdrop, style: &Style, x: i32, y: i32, dst: &mut u32) {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let (d, nx, ny) = edge(self.r, self.radius, fx, fy);
        if d > -0.5 && self.shadow > 0.0 {
            over(dst, self.shade(edge(self.r, self.radius, fx, fy - self.reach().1).0), 1.0);
        }
        let inside = (0.5 - d).clamp(0.0, 1.0);
        if inside <= 0.0 {
            return;
        }
        let depth = (-d).max(0.0);
        // Perto da borda o vidro é curvo: mostra a imagem de um ponto mais para dentro.
        // Cada cor entorta numa medida, como num prisma
        let col = if depth < self.bezel {
            let (bend, clear) = self.bent(style, depth);
            std::array::from_fn(|i| {
                let (sx, sy) = (fx - nx * bend[i], fy - ny * bend[i]);
                let (b, s) = (back.soft(sx, sy, i), back.crisp(sx, sy, i));
                b + (s - b) * clear
            })
        } else {
            back.blurred(fx, fy)
        };
        let light = self.light(style, depth, (nx * 0.55 + ny * 0.835).abs());
        over(dst, pack(tint(col, style).map(|v| v + (255.0 - v) * light), 1.0), inside);
    }
}

/// Desenha uma peça de vidro. A captura em `back` cobre a mesma área que `c`.
pub fn pane(c: &mut Canvas, back: &Backdrop, style: &Style, s: &Shape) {
    let (r, (reach, drop)) = (s.r, s.reach());
    let x0 = ((r.x - reach) as i32).max(0);
    let x1 = ((r.x + r.w + reach).ceil() as i32).min(c.w);
    let y0 = ((r.y - reach) as i32).max(0);
    let y1 = ((r.y + r.h + reach + drop).ceil() as i32).min(c.h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    // Fora dos cantos a borda é reta, e quase toda a conta se repete ao longo dela
    let far = s.bezel.max(s.radius);
    let (sx0, sx1) = (((r.x + far).ceil() as i32).clamp(x0, x1), ((r.x + r.w - far).floor() as i32).clamp(x0, x1));
    let (sy0, sy1) = (((r.y + far + drop).ceil() as i32 + 1).clamp(y0, y1), ((r.y + r.h - far).floor() as i32).clamp(y0, y1));
    let ready = !back.blur.is_empty() && sx1 > sx0;
    let small = if ready { back.tinted(style) } else { vec![] };
    let mut rows = Rows::default();
    let sides: Vec<Column> = if ready && sy1 > sy0 { (x0..sx0).chain(sx1..x1).map(|x| Column::new(s, style, x)).collect() } else { vec![] };
    for y in y0..y1 {
        let line = &mut c.px[(y * c.w) as usize..((y + 1) * c.w) as usize];
        if !ready {
            (x0..x1).for_each(|x| s.pixel(back, style, x, y, &mut line[x as usize]));
            continue;
        }
        rows.draw(back, style, s, &small, y, sx0, &mut line[sx0 as usize..sx1 as usize]);
        if (sy0..sy1).contains(&y) {
            for col in &sides {
                col.draw(back, style, y, &mut line[col.x as usize]);
            }
        } else {
            (x0..sx0).chain(sx1..x1).for_each(|x| s.pixel(back, style, x, y, &mut line[x as usize]));
        }
    }
}

/// Trecho reto em cima e embaixo: numa linha, só muda o que está atrás.
#[derive(Default)]
struct Rows {
    line: Vec<[u32; 3]>,
    soft: Vec<[f32; 3]>,
}

impl Rows {
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, back: &Backdrop, style: &Style, s: &Shape, small: &[[u32; 3]], y: i32, from: i32, out: &mut [u32]) {
        let (fy, mid) = (y as f32 + 0.5, s.r.y + s.r.h / 2.0);
        let (d, side) = ((fy - mid).abs() - s.r.h / 2.0, (fy - mid).signum());
        if d > -0.5 && s.shadow > 0.0 {
            let shade = s.shade((fy - s.reach().1 - mid).abs() - s.r.h / 2.0);
            if shade != 0 {
                out.iter_mut().for_each(|p| over(p, shade, 1.0));
            }
        }
        let inside = (0.5 - d).clamp(0.0, 1.0);
        if inside <= 0.0 {
            return;
        }
        let depth = (-d).max(0.0);
        if depth >= s.bezel {
            return back.stretch(small, y, from, &mut self.line, out);
        }
        let (bend, clear) = s.bent(style, depth);
        let light = s.light(style, depth, 0.835);
        // As duas linhas de cada imagem entre as quais cai a altura entortada, por cor
        let (bw, w) = (back.bw as usize, back.w as usize);
        let pair = |v: f32, n: i32| {
            let v = v.clamp(0.0, (n - 1) as f32);
            (v as usize, (v as usize + 1).min(n as usize - 1), v - v.floor())
        };
        self.soft.clear();
        self.soft.resize(bw, [0.0; 3]);
        let mut crisp = [(&back.sharp[..0], &back.sharp[..0], 0.0f32); 3];
        for i in 0..3 {
            let at = fy - side * bend[i];
            let shift = 16 - 8 * i as u32;
            let (a, b, f) = pair(at / SHRINK as f32 - 0.5, back.bh);
            for (v, (p, q)) in self.soft.iter_mut().zip(back.blur[a * bw..][..bw].iter().zip(&back.blur[b * bw..][..bw])) {
                let (p, q) = ((p >> shift & 255) as f32, (q >> shift & 255) as f32);
                v[i] = p + (q - p) * f;
            }
            let (a, b, f) = pair(at - 0.5, back.h);
            crisp[i] = (&back.sharp[a * w..][..w], &back.sharp[b * w..][..w], f);
        }
        for (x, p) in (from..).zip(out) {
            let e = (2 * x - 3).clamp(0, (back.bw - 1) * 8);
            let (l, f) = ((e >> 3) as usize, (e & 7) as f32 / 8.0);
            let (a, b) = (self.soft[l], self.soft[(l + 1).min(bw - 1)]);
            let col = std::array::from_fn(|i| {
                let blur = a[i] + (b[i] - a[i]) * f;
                let (up, down, g) = crisp[i];
                let shift = 16 - 8 * i as u32;
                let (u, v) = ((up[x as usize] >> shift & 255) as f32, (down[x as usize] >> shift & 255) as f32);
                blur + (u + (v - u) * g - blur) * clear
            });
            over(p, pack(tint(col, style).map(|v| v + (255.0 - v) * light), 1.0), inside);
        }
    }
}

/// Coluna dos lados retos: só a altura muda.
struct Column {
    x: i32,
    shade: u32,
    inside: f32,
    /// De onde vem cada cor, e quanto da imagem nítida; `None` no miolo
    bent: Option<([f32; 3], f32)>,
    light: f32,
}

impl Column {
    fn new(s: &Shape, style: &Style, x: i32) -> Self {
        let (fx, mid) = (x as f32 + 0.5, s.r.x + s.r.w / 2.0);
        let (d, side) = ((fx - mid).abs() - s.r.w / 2.0, (fx - mid).signum());
        let depth = (-d).max(0.0);
        Column {
            x,
            shade: if d > -0.5 && s.shadow > 0.0 { s.shade(d) } else { 0 },
            inside: (0.5 - d).clamp(0.0, 1.0),
            bent: (depth < s.bezel).then(|| {
                let (bend, clear) = s.bent(style, depth);
                (bend.map(|b| fx - side * b), clear)
            }),
            light: s.light(style, depth, 0.55),
        }
    }

    fn draw(&self, back: &Backdrop, style: &Style, y: i32, dst: &mut u32) {
        if self.shade != 0 {
            over(dst, self.shade, 1.0);
        }
        if self.inside <= 0.0 {
            return;
        }
        let fy = y as f32 + 0.5;
        let col = match self.bent {
            Some((sx, clear)) => std::array::from_fn(|i| {
                let (b, s) = (back.soft(sx[i], fy, i), back.crisp(sx[i], fy, i));
                b + (s - b) * clear
            }),
            None => back.blurred(self.x as f32 + 0.5, fy),
        };
        over(dst, pack(tint(col, style).map(|v| v + (255.0 - v) * self.light), 1.0), self.inside);
    }
}

/// Cores mais vivas e, por cima, a do tema.
fn tint(c: [f32; 3], style: &Style) -> [f32; 3] {
    let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
    std::array::from_fn(|i| {
        let v = l + (c[i] - l) * style.saturation;
        v + (style.tint[i] - v) * style.cover
    })
}

/// Imagem pronta entrando em cena: deslocada `shift` linhas para baixo e com `alpha` de opacidade.
pub fn appear(c: &mut Canvas, shift: i32, alpha: f32) {
    let len = c.px.len();
    let gap = ((shift.unsigned_abs() as usize) * c.w as usize).min(len);
    if shift > 0 {
        c.px.copy_within(..len - gap, gap);
        c.px[..gap].fill(0);
    } else if shift < 0 {
        c.px.copy_within(gap.., 0);
        c.px[len - gap..].fill(0);
    }
    let a = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
    if a < 256 {
        for p in c.px.iter_mut() {
            *p = ((*p >> 8 & 0xff00ff) * a & 0xff00ff00) | ((*p & 0xff00ff) * a >> 8 & 0xff00ff);
        }
    }
}

/// Retângulo arredondado de uma cor só. Com raio igual à metade, vira círculo.
pub fn fill(c: &mut Canvas, r: Rect, radius: f32, rgb: u32, alpha: f32) {
    let src = premul(rgb, 1.0);
    let (top, end) = c.rows();
    for y in (r.y as i32 - 1).max(top)..((r.y + r.h) as i32 + 2).min(end) {
        for x in (r.x as i32 - 1).max(0)..((r.x + r.w) as i32 + 2).min(c.w) {
            let d = edge(r, radius, x as f32 + 0.5, y as f32 + 0.5).0;
            over(&mut c.px[(y * c.w + x) as usize], src, (0.5 - d).clamp(0.0, 1.0) * alpha);
        }
    }
}

/// Ícone quadrado, já com alfa pré-multiplicado. Guarda uma cópia com metade do tamanho, para encolher sem
/// serrilhar, e se houver uma do tamanho exato em repouso, que sai nítida.
pub struct Icon {
    full: Sheet,
    half: Sheet,
    rest: Option<Sheet>,
}

/// Imagem com uma margem transparente de um ponto: a borda se mistura sem conferir limites a cada ponto.
struct Sheet {
    n: i32,
    px: Vec<u32>,
}

impl Sheet {
    fn new(n: i32, src: &[u32]) -> Self {
        let m = (n + 2) as usize;
        let mut px = vec![0; m * m];
        for (y, row) in src.chunks_exact(n as usize).enumerate() {
            px[(y + 1) * m + 1..][..n as usize].copy_from_slice(row);
        }
        Sheet { n, px }
    }
}

/// Mistura duas cores inteiras de uma vez; `f` de 0 a 256.
fn blend(a: u32, b: u32, f: u32) -> u32 {
    const M: u32 = 0x00ff00ff;
    let low = ((a & M) * (256 - f) + (b & M) * f) >> 8 & M;
    let high = ((a >> 8 & M) * (256 - f) + (b >> 8 & M) * f) & !M;
    low | high
}

/// Como `over`, com a opacidade de 0 a 256.
fn lay(dst: &mut u32, src: u32, a: u32) {
    let src = if a >= 256 { src } else { blend(0, src, a) };
    let keep = 256 - (src >> 24) - (src >> 31);
    if keep == 256 {
        return;
    }
    const M: u32 = 0x00ff00ff;
    let d = *dst;
    let low = ((d & M) * keep >> 8 & M) + (src & M);
    let high = ((d >> 8 & M) * keep & !M).wrapping_add(src & !M);
    *dst = low & M | high;
}

impl Icon {
    pub fn new(size: i32, px: Vec<u32>) -> Self {
        let h = size / 2;
        let mut half = Vec::with_capacity((h * h) as usize);
        for y in 0..h {
            for x in 0..h {
                let i = (y * 2 * size + x * 2) as usize;
                let four = [px[i], px[i + 1], px[i + size as usize], px[i + size as usize + 1]];
                half.push([24, 16, 8, 0].iter().fold(0, |v, s| v | (four.iter().map(|p| p >> s & 255).sum::<u32>() / 4) << s));
            }
        }
        Icon { full: Sheet::new(size, &px), half: Sheet::new(h, &half), rest: None }
    }

    /// Junta a imagem do tamanho em que o ícone fica parado.
    pub fn with_rest(mut self, size: i32, px: Vec<u32>) -> Self {
        self.rest = (px.len() == (size * size) as usize).then(|| Sheet::new(size, &px));
        self
    }

    pub fn draw(&self, c: &mut Canvas, x: f32, y: f32, size: f32, alpha: f32) {
        // Numa página parada, o ícone cai num ponto inteiro e sai nítido
        let (x, y) = if self.rest.as_ref().is_some_and(|r| r.n as f32 == size) { (x.round(), y.round()) } else { (x, y) };
        self.put(c, (x + size / 2.0, y + size / 2.0), (size, size), 0.0, alpha);
    }

    /// Desenha pelo centro, com largura e altura próprias e um giro em radianos.
    pub fn put(&self, c: &mut Canvas, center: (f32, f32), size: (f32, f32), turn: f32, alpha: f32) {
        let (w, h, a) = (size.0, size.1, (alpha.clamp(0.0, 1.0) * 256.0) as u32);
        if w < 0.5 || h < 0.5 || a == 0 {
            return;
        }
        let (top, end) = c.rows();
        let rest = self.rest.as_ref().filter(|r| turn == 0.0 && w == r.n as f32 && h == w);
        let (left, up) = (center.0 - w / 2.0, center.1 - h / 2.0);
        // Arredondar um ícone que está andando o faria tremer ao lado do vidro, que anda liso
        if let Some(r) = rest.filter(|_| (left - left.round()).abs() < 0.02 && (up - up.round()).abs() < 0.02) {
            // Parado: ponto por ponto, sem recalcular nada
            let (n, m, x0, y0) = (r.n, r.n + 2, left.round() as i32, up.round() as i32);
            for y in y0.max(top)..(y0 + n).min(end) {
                for x in x0.max(0)..(x0 + n).min(c.w) {
                    lay(&mut c.px[(y * c.w + x) as usize], r.px[((y - y0 + 1) * m + x - x0 + 1) as usize], a);
                }
            }
            return;
        }
        let s = if let Some(r) = rest { r } else if w.max(h) < self.full.n as f32 * 0.62 { &self.half } else { &self.full };
        let (n, m) = (s.n as f32, s.n + 2);
        let (sin, cos) = turn.sin_cos();
        // Metade do quadro girado, mais a margem
        let (ex, ey) = ((w * cos.abs() + h * sin.abs()) / 2.0 + 1.0, (w * sin.abs() + h * cos.abs()) / 2.0 + 1.0);
        let (x0, x1) = (((center.0 - ex) as i32).max(0), ((center.0 + ex).ceil() as i32).min(c.w));
        let (y0, y1) = (((center.1 - ey) as i32).max(top), ((center.1 + ey).ceil() as i32).min(end));
        // Um ponto na tela anda isto na imagem, em 1/65536 de ponto dela
        const ONE: f32 = 65536.0;
        let (ux, vx) = ((cos * n / w * ONE) as i64, (-sin * n / h * ONE) as i64);
        let limit = (m as i64 - 1) << 16;
        for y in y0..y1 {
            let (dx, dy) = (x0 as f32 + 0.5 - center.0, y as f32 + 0.5 - center.1);
            // +0.5: a margem transparente soma 1, e o centro do primeiro ponto fica em 0.5
            let mut u = (((dx * cos + dy * sin) * n / w + n / 2.0 + 0.5) * ONE) as i64;
            let mut v = (((dy * cos - dx * sin) * n / h + n / 2.0 + 0.5) * ONE) as i64;
            let row = &mut c.px[(y * c.w) as usize..];
            for x in x0..x1 {
                if u >= 0 && v >= 0 && u < limit && v < limit {
                    let i = ((v >> 16) as i32 * m + (u >> 16) as i32) as usize;
                    let (fu, fv) = ((u >> 8 & 255) as u32, (v >> 8 & 255) as u32);
                    let p = blend(blend(s.px[i], s.px[i + 1], fu), blend(s.px[i + m as usize], s.px[i + m as usize + 1], fu), fv);
                    lay(&mut row[x as usize], p, a);
                }
                u += ux;
                v += vx;
            }
        }
    }
}

/// Mancha de luz redonda, que some aos poucos até a borda.
pub fn glow(c: &mut Canvas, center: (f32, f32), radius: f32, rgb: u32, alpha: f32) {
    let src = premul(rgb, 1.0);
    let (top, end) = c.rows();
    for y in ((center.1 - radius) as i32).max(top)..((center.1 + radius).ceil() as i32).min(end) {
        for x in ((center.0 - radius) as i32).max(0)..((center.0 + radius).ceil() as i32).min(c.w) {
            let (dx, dy) = (x as f32 + 0.5 - center.0, y as f32 + 0.5 - center.1);
            let t = 1.0 - (dx * dx + dy * dy) / (radius * radius);
            if t > 0.0 {
                over(&mut c.px[(y * c.w + x) as usize], src, t * t * alpha);
            }
        }
    }
}

/// Desenha uma imagem pronta do tamanho do quadro, encolhida em volta de um ponto e com transparência.
pub fn zoom(c: &mut Canvas, page: &[u32], about: (f32, f32), k: f32, alpha: f32) {
    let a = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let (w, h) = (c.w, c.h);
    let step = (65536.0 / k) as i64;
    for y in 0..h {
        let v = (((y as f32 + 0.5 - about.1) / k + about.1 - 0.5) * 65536.0) as i64;
        let row = &mut c.px[(y * w) as usize..((y + 1) * w) as usize];
        if v < 0 || v >= ((h as i64) - 1) << 16 {
            row.fill(0);
            continue;
        }
        let (up, down) = (&page[((v >> 16) * w as i64) as usize..][..w as usize], &page[(((v >> 16) + 1) * w as i64) as usize..][..w as usize]);
        let fv = (v >> 8 & 255) as u32;
        let mut u = (((0.5 - about.0) / k + about.0 - 0.5) * 65536.0) as i64;
        for p in row.iter_mut() {
            *p = if u >= 0 && u < ((w as i64) - 1) << 16 {
                let (i, fu) = ((u >> 16) as usize, (u >> 8 & 255) as u32);
                let q = blend(blend(up[i], up[i + 1], fu), blend(down[i], down[i + 1], fu), fv);
                if a < 256 { blend(0, q, a) } else { q }
            } else {
                0
            };
            u += step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistura_respeita_os_extremos() {
        let mut d = 0xff102030;
        over(&mut d, 0, 1.0);
        assert_eq!(d, 0xff102030);
        over(&mut d, 0xffaabbcc, 1.0);
        assert_eq!(d, 0xffaabbcc);
    }

    #[test]
    fn fundo_liso_continua_liso() {
        let mut b = Backdrop::default();
        let px = vec![0x00406080; 97 * 41];
        assert!(b.update(&px, 97, 41, 0..41));
        assert!(!b.update(&px, 97, 41, 0..41));
        for (x, y) in [(0.0, 0.0), (96.0, 40.0), (50.0, 20.0)] {
            assert_eq!(b.blurred(x, y), [64.0, 96.0, 128.0]);
        }
    }

    /// Fundo colorido e irregular, sempre o mesmo.
    fn noisy(w: i32, h: i32) -> Backdrop {
        let mut b = Backdrop::default();
        let px: Vec<u32> = (0..w * h).map(|i| ((i % w) * 255 / w) as u32 | (((i / w) * 255 / h) as u32) << 8 | ((i / 37 * 91) as u32 & 255) << 16).collect();
        b.update(&px, w, h, 0..h);
        b
    }

    fn split4(c: u32) -> [i32; 4] {
        [24, 16, 8, 0].map(|s| (c >> s & 255) as i32)
    }

    /// Os caminhos rápidos (retas e miolo) contra a conta completa, ponto por ponto.
    #[test]
    fn vidro_rapido_igual_ao_completo() {
        let (w, h) = (331, 187);
        let b = noisy(w, h);
        let shapes = [
            (Rect { x: 16.0, y: 16.0, w: 299.0, h: 155.0 }, 24.0, 20.0), // painel
            (Rect { x: 40.3, y: 60.0, w: 240.6, h: 53.2 }, 17.0, 16.0),  // Dock, com posição quebrada
            (Rect { x: -60.0, y: -60.0, w: 451.0, h: 88.0 }, 0.0, 7.0),  // barra do topo
            (Rect { x: 20.0, y: 20.0, w: 30.0, h: 30.0 }, 15.0, 9.0),    // pequeno demais para ter retas
            (Rect { x: 100.0, y: 30.0, w: 60.0, h: 140.0 }, 8.0, 14.0),  // estreito e alto
        ];
        for (name, style) in &STYLES {
            for (r, radius, bezel) in shapes {
                let s = Shape { r, radius, bezel, scale: 1.0, shadow: 0.3 };
                let mut fast = vec![0u32; (w * h) as usize];
                pane(&mut Canvas { px: &mut fast, w, h, clip: None }, &b, style, &s);
                for y in 0..h {
                    for x in 0..w {
                        let mut want = 0;
                        s.pixel(&b, style, x, y, &mut want);
                        let (a, b) = (split4(want), split4(fast[(y * w + x) as usize]));
                        let off = (0..4).map(|i| (a[i] - b[i]).abs()).max().unwrap();
                        assert!(off <= 3, "{name} {r:?} em {x},{y}: {a:?} e {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn icone_parado_sai_igual_a_imagem() {
        let px: Vec<u32> = (0..24 * 24).map(|i| 0xff000000 | (i * 7919) as u32 & 0xffffff).collect();
        let icon = Icon::new(48, vec![0xff808080; 48 * 48]).with_rest(24, px.clone());
        let mut out = vec![0u32; 40 * 40];
        icon.draw(&mut Canvas { px: &mut out, w: 40, h: 40, clip: None }, 8.3, 7.8, 24.0, 1.0);
        for y in 0..24 {
            for x in 0..24 {
                assert_eq!(out[(y + 8) * 40 + x + 8], px[y * 24 + x]);
            }
        }
    }

    #[test]
    fn icone_escalado_girado_e_fora_do_quadro() {
        let icon = Icon::new(32, vec![0xff336699; 32 * 32]);
        let mut out = vec![0u32; 60 * 60];
        let mut c = Canvas { px: &mut out, w: 60, h: 60, clip: None };
        icon.put(&mut c, (30.0, 30.0), (40.0, 40.0), 0.0, 1.0);
        assert_eq!(c.px[30 * 60 + 30], 0xff336699);
        assert_eq!(c.px[30 * 60 + 12], 0xff336699);
        assert_eq!(c.px[5 * 60 + 5], 0);
        // Área pintada parecida com a do quadrado, mesmo girado
        for turn in [0.3, 0.8, -1.2] {
            c.px.fill(0);
            icon.put(&mut c, (30.0, 30.0), (30.0, 30.0), turn, 1.0);
            let area: f32 = c.px.iter().map(|p| (p >> 24) as f32 / 255.0).sum();
            assert!((area - 900.0).abs() < 45.0, "giro {turn}: {area}");
        }
        for at in [(-10.0, -10.0), (0.0, 59.0), (70.0, 30.0), (1000.0, -1000.0)] {
            icon.put(&mut c, at, (30.0, 50.0), 0.4, 0.5);
        }
        icon.put(&mut c, (30.0, 30.0), (0.0, 30.0), 0.0, 1.0);
        // Cor nunca passa do alfa
        assert!(c.px.iter().all(|p| split4(*p)[1..].iter().all(|v| *v <= split4(*p)[0] + 2)));
    }

    #[test]
    fn mistura_rapida_perto_da_exata() {
        for (d, s) in [(0xff102030, 0x80402010), (0x80402010, 0xff112233), (0, 0x40101010), (0xffffffff, 0x01010101), (0x7f7f7f7f, 0)] {
            let (mut a, mut b) = (d, d);
            over(&mut a, s, 1.0);
            lay(&mut b, s, 256);
            for i in 0..4 {
                assert!((split4(a)[i] - split4(b)[i]).abs() <= 2, "{d:x} {s:x}: {a:x} e {b:x}");
            }
        }
    }

    #[test]
    fn aproximar_a_pagina() {
        let page: Vec<u32> = (0..50 * 40).map(|_| 0xff204060).collect();
        let mut out = vec![1u32; 50 * 40];
        let mut c = Canvas { px: &mut out, w: 50, h: 40, clip: None };
        zoom(&mut c, &page, (25.0, 40.0), 1.0, 1.0);
        assert_eq!(c.px[20 * 50 + 25], 0xff204060);
        zoom(&mut c, &page, (25.0, 40.0), 0.8, 0.5);
        assert_eq!(c.px[2 * 50 + 25], 0, "encolheu para baixo");
        assert_eq!(c.px[30 * 50 + 25] >> 24, 127);
    }

    #[test]
    fn entrada_em_cena_desloca_e_clareia() {
        let mut px: Vec<u32> = (0..12).map(|i| 0xff000000 | i).collect();
        let mut c = Canvas { px: &mut px, w: 3, h: 4, clip: None };
        appear(&mut c, 1, 1.0);
        assert_eq!(c.px[..6], [0, 0, 0, 0xff000000, 0xff000001, 0xff000002]);
        appear(&mut c, -1, 1.0);
        assert_eq!(c.px[..3], [0xff000000, 0xff000001, 0xff000002]);
        assert_eq!(c.px[9..], [0, 0, 0]);
        appear(&mut c, 0, 0.5);
        assert_eq!(c.px[0] >> 24, 127);
        appear(&mut c, 99, 1.0);
        assert!(c.px.iter().all(|p| *p == 0));
    }

    #[test]
    fn sem_captura_desenha_mesmo_assim() {
        let mut px = vec![0; 60 * 40];
        let mut c = Canvas { px: &mut px, w: 60, h: 40, clip: None };
        pane(&mut c, &Backdrop::default(), &STYLES[0].1, &Shape { r: Rect { x: 5.0, y: 5.0, w: 50.0, h: 30.0 }, radius: 9.0, bezel: 10.0, scale: 1.0, shadow: 0.3 });
        assert_eq!(px[20 * 60 + 30] >> 24, 255);
    }

    #[test]
    fn janela_que_cresce_mantem_a_imagem_no_lugar() {
        let b = noisy(80, 40);
        let m = b.moved(-10, 5, 100, 30);
        assert_eq!((m.w, m.h), (100, 30));
        assert_eq!(m.sharp[7 * 100 + 30], b.sharp[12 * 80 + 20]);
        assert_eq!(m.sharp[0], b.sharp[5 * 80], "fora da imagem, repete a borda");
        assert_eq!(Backdrop::default().moved(1, 1, 10, 10).w, 0);
    }

    #[test]
    fn so_avisa_mudanca_nas_linhas_pedidas() {
        let mut b = Backdrop::default();
        let mut px = vec![0; 40 * 20];
        b.update(&px, 40, 20, 10..20);
        px[0] = 0x00ffffff;
        assert!(!b.update(&px, 40, 20, 10..20));
        px[15 * 40..].fill(0x00020202);
        assert!(!b.update(&px, 40, 20, 10..20), "mudança invisível");
        px[15 * 40..].fill(0x00ffffff);
        assert!(b.update(&px, 40, 20, 10..20));
    }

    #[test]
    fn cor_nunca_passa_do_alfa() {
        let mut b = Backdrop::default();
        b.update(&vec![0x00ffffff; 200 * 80], 200, 80, 0..80);
        let mut px = vec![0; 200 * 80];
        let mut c = Canvas { px: &mut px, w: 200, h: 80, clip: None };
        for (_, s) in &STYLES {
            pane(&mut c, &b, s, &Shape { r: Rect { x: 20.0, y: 15.0, w: 160.0, h: 50.0 }, radius: 18.0, bezel: 16.0, scale: 1.0, shadow: 0.3 });
        }
        for p in px {
            let a = p >> 24;
            assert!((p >> 16 & 255) <= a + 1 && (p >> 8 & 255) <= a + 1 && (p & 255) <= a + 1);
        }
    }
}
