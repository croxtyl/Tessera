//! Formulas written in LaTeX. Covers what people write in chats; what isn't known is shown as it was typed.
use egui::{Color32, FontId, Painter, Pos2, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Letters { text: String, slanted: bool, bold: bool }, Row(Vec<Node>), Space(f32),
    Fraction { above: Box<Node>, below: Box<Node>, line: bool }, Root { of: Box<Node>, power: Option<Box<Node>> },
    /// Something above and below, either at the side or, for sums in the middle of a page, in line with it.
    Marks { on: Box<Node>, up: Option<Box<Node>>, down: Option<Box<Node>>, limits: bool },
    Fence { open: String, inner: Box<Node>, close: String }, Grid { rows: Vec<Vec<Node>>, left: bool }, Over { on: Box<Node>, mark: char },
}

/// Deeper nesting than this is no formula any more.
const DEEPEST: usize = 40;

const SIGNS: &[(&str, &str)] = &[
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ϵ"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"),
    ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"), ("tau", "τ"), ("upsilon", "υ"), ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Upsilon", "Υ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    ("sum", "∑"), ("prod", "∏"), ("coprod", "∐"), ("int", "∫"), ("iint", "∬"), ("iiint", "∭"), ("oint", "∮"), ("bigcup", "⋃"), ("bigcap", "⋂"),
    ("times", "×"), ("cdot", "·"), ("div", "÷"), ("pm", "±"), ("mp", "∓"), ("ast", "∗"), ("star", "⋆"), ("circ", "∘"), ("bullet", "•"), ("oplus", "⊕"), ("otimes", "⊗"), ("ominus", "⊖"),
    ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"), ("neq", "≠"), ("ne", "≠"), ("approx", "≈"), ("equiv", "≡"), ("sim", "∼"), ("simeq", "≃"), ("cong", "≅"), ("propto", "∝"), ("ll", "≪"), ("gg", "≫"),
    ("in", "∈"), ("notin", "∉"), ("ni", "∋"), ("subset", "⊂"), ("supset", "⊃"), ("subseteq", "⊆"), ("supseteq", "⊇"), ("cup", "∪"), ("cap", "∩"), ("setminus", "∖"), ("emptyset", "∅"), ("varnothing", "∅"),
    ("forall", "∀"), ("exists", "∃"), ("nexists", "∄"), ("neg", "¬"), ("lnot", "¬"), ("land", "∧"), ("wedge", "∧"), ("lor", "∨"), ("vee", "∨"), ("top", "⊤"), ("bot", "⊥"), ("perp", "⊥"), ("mid", "∣"), ("parallel", "∥"),
    ("to", "→"), ("rightarrow", "→"), ("leftarrow", "←"), ("gets", "←"), ("leftrightarrow", "↔"), ("Rightarrow", "⇒"), ("implies", "⟹"), ("Leftarrow", "⇐"), ("Leftrightarrow", "⇔"), ("iff", "⟺"), ("mapsto", "↦"), ("uparrow", "↑"), ("downarrow", "↓"),
    ("infty", "∞"), ("partial", "∂"), ("nabla", "∇"), ("hbar", "ℏ"), ("ell", "ℓ"), ("Re", "ℜ"), ("Im", "ℑ"), ("aleph", "ℵ"), ("angle", "∠"), ("triangle", "△"), ("square", "□"), ("prime", "′"), ("degree", "°"), ("dagger", "†"),
    ("ldots", "…"), ("dots", "…"), ("cdots", "⋯"), ("vdots", "⋮"),
];
const NAMES: &[&str] = &["sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln", "lg", "exp", "det", "dim", "ker", "deg", "gcd", "lim", "max", "min", "sup", "inf"];
const FENCES: &[(&str, &str)] = &[("langle", "⟨"), ("rangle", "⟩"), ("lfloor", "⌊"), ("rfloor", "⌋"), ("lceil", "⌈"), ("rceil", "⌉"), ("lbrace", "{"), ("rbrace", "}"), ("lvert", "|"), ("rvert", "|"), ("lVert", "‖"), ("rVert", "‖")];

struct Reader<'a> { rest: &'a str, deep: usize }

fn sign(name: &str) -> Option<&'static str> { SIGNS.iter().chain(FENCES).find(|s| s.0 == name).map(|s| s.1) }
fn upright(text: impl Into<String>) -> Node { Node::Letters { text: text.into(), slanted: false, bold: false } }

impl Reader<'_> {
    fn skip(&mut self) { self.rest = self.rest.trim_start(); }
    fn next(&mut self) -> Option<char> { let c = self.rest.chars().next()?; self.rest = &self.rest[c.len_utf8()..]; Some(c) }
    fn eat(&mut self, text: &str) -> bool { self.skip(); if let Some(rest) = self.rest.strip_prefix(text) { self.rest = rest; true } else { false } }

    /// The name behind a backslash; a sign on its own counts as one.
    fn name(&mut self) -> String {
        let end = self.rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(self.rest.len());
        if end == 0 { return self.next().map(String::from).unwrap_or_default(); }
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        name.into()
    }

    /// Everything up to the closing brace, as text.
    fn raw(&mut self) -> String {
        if !self.eat("{") { return self.next().map(String::from).unwrap_or_default(); }
        let (mut out, mut open) = (String::new(), 1);
        while let Some(c) = self.next() { match c { '{' => open += 1, '}' => { open -= 1; if open == 0 { break; } } _ => {} } out.push(c); }
        out
    }

    fn argument(&mut self) -> Node {
        self.skip();
        if self.eat("{") { let inner = self.row(&["}"]); self.eat("}"); inner } else { self.one().unwrap_or(Node::Row(Vec::new())) }
    }

    fn fence(&mut self) -> String {
        self.skip();
        match self.next() { Some('\\') => { let name = self.name(); sign(&name).map_or(name, Into::into) } Some('.') | None => String::new(), Some(c) => c.into() }
    }

    fn row(&mut self, ends: &[&str]) -> Node {
        let mut out = Vec::new();
        self.deep += 1;
        while !self.rest.is_empty() && self.deep < DEEPEST {
            self.skip();
            if self.rest.is_empty() || ends.iter().any(|e| self.rest.starts_with(e)) { break; }
            let Some(mut on) = self.one() else { continue };
            let (mut up, mut down) = (None, None);
            loop {
                if up.is_none() && self.eat("^") { up = Some(Box::new(self.argument())); }
                else if down.is_none() && self.eat("_") { down = Some(Box::new(self.argument())); }
                else if up.is_none() && self.eat("'") { let mut text = "′".to_owned(); while self.eat("'") { text.push('′'); } up = Some(Box::new(upright(text))); }
                else { break; }
            }
            if up.is_some() || down.is_some() {
                let limits = matches!(&on, Node::Letters { text, .. } if matches!(text.as_str(), "∑" | "∏" | "∐" | "⋃" | "⋂" | "lim" | "max" | "min" | "sup" | "inf"));
                on = Node::Marks { on: Box::new(on), up, down, limits };
            }
            out.push(on);
        }
        if self.deep >= DEEPEST { self.rest = ""; }
        self.deep -= 1;
        if out.len() == 1 { out.remove(0) } else { Node::Row(out) }
    }

    fn grid(&mut self, kind: &str) -> Node {
        let mut rows = vec![Vec::new()];
        // How the columns are set doesn't matter here.
        if kind == "array" { self.raw(); }
        loop {
            let cell = self.row(&["&", "\\\\", "\\end"]);
            rows.last_mut().unwrap().push(cell);
            if self.eat("&") { continue; }
            if self.eat("\\\\") { rows.push(Vec::new()); continue; }
            break;
        }
        if self.eat("\\end") { self.raw(); }
        if rows.last().is_some_and(|r| matches!(&r[..], [Node::Row(r)] if r.is_empty())) { rows.pop(); }
        let grid = Node::Grid { rows, left: matches!(kind, "cases" | "aligned" | "align" | "align*") };
        let (open, close) = match kind { "pmatrix" => ("(", ")"), "bmatrix" => ("[", "]"), "Bmatrix" => ("{", "}"), "vmatrix" => ("|", "|"), "Vmatrix" => ("‖", "‖"), "cases" => ("{", ""), _ => return grid };
        Node::Fence { open: open.into(), inner: Box::new(grid), close: close.into() }
    }

    fn one(&mut self) -> Option<Node> {
        // Everything that takes others into itself passes here, so nobody can nest without end.
        if self.deep >= DEEPEST { self.rest = ""; return None; }
        self.deep += 1;
        let node = self.piece();
        self.deep -= 1;
        node
    }

    fn piece(&mut self) -> Option<Node> {
        self.skip();
        let first = self.next()?;
        Some(match first {
            '{' => { let inner = self.row(&["}"]); self.eat("}"); inner }
            '}' | '&' => return None,
            '\\' => {
                let name = self.name();
                match name.as_str() {
                    "frac" | "dfrac" | "tfrac" | "cfrac" => Node::Fraction { above: Box::new(self.argument()), below: Box::new(self.argument()), line: true },
                    "binom" => Node::Fence { open: "(".into(), inner: Box::new(Node::Fraction { above: Box::new(self.argument()), below: Box::new(self.argument()), line: false }), close: ")".into() },
                    "sqrt" => { let power = self.eat("[").then(|| { let inner = self.row(&["]"]); self.eat("]"); Box::new(inner) }); Node::Root { of: Box::new(self.argument()), power } }
                    "text" | "mathrm" | "operatorname" | "textrm" | "mathsf" | "mathtt" => upright(self.raw()),
                    "mathbf" | "textbf" | "boldsymbol" | "bm" => Node::Letters { text: self.raw(), slanted: false, bold: true },
                    "mathbb" => upright(self.raw().chars().map(|c| match c { 'R' => 'ℝ', 'N' => 'ℕ', 'Z' => 'ℤ', 'Q' => 'ℚ', 'C' => 'ℂ', 'P' => 'ℙ', 'H' => 'ℍ', c => c }).collect::<String>()),
                    "mathcal" | "mathfrak" | "mathit" | "mathscr" => Node::Letters { text: self.raw(), slanted: true, bold: false },
                    "left" => { let open = self.fence(); let inner = self.row(&["\\right"]); let close = if self.eat("\\right") { self.fence() } else { String::new() }; Node::Fence { open, inner: Box::new(inner), close } }
                    "begin" => { let kind = self.raw(); self.grid(&kind) }
                    "hat" | "widehat" => Node::Over { on: Box::new(self.argument()), mark: '^' },
                    "bar" | "overline" => Node::Over { on: Box::new(self.argument()), mark: '-' },
                    "vec" => Node::Over { on: Box::new(self.argument()), mark: '>' },
                    "dot" => Node::Over { on: Box::new(self.argument()), mark: '.' },
                    "ddot" => Node::Over { on: Box::new(self.argument()), mark: ':' },
                    "tilde" | "widetilde" => Node::Over { on: Box::new(self.argument()), mark: '~' },
                    "underline" => Node::Over { on: Box::new(self.argument()), mark: '_' },
                    "," | ":" | ">" => Node::Space(0.2), ";" | " " => Node::Space(0.3), "quad" => Node::Space(1.0), "qquad" => Node::Space(2.0), "!" => Node::Space(-0.12),
                    "displaystyle" | "textstyle" | "limits" | "nolimits" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" => return None,
                    "{" | "}" | "%" | "$" | "#" | "&" | "_" => upright(name),
                    "|" => upright("‖"),
                    _ => match sign(&name) { Some(sign) => upright(sign), None if NAMES.contains(&name.as_str()) => upright(name), None => upright(format!("\\{name}")) },
                }
            }
            c if c.is_ascii_digit() => { let end = self.rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(self.rest.len()); let (more, rest) = self.rest.split_at(end); self.rest = rest; upright(format!("{c}{more}")) }
            c if c.is_alphabetic() => Node::Letters { text: c.into(), slanted: true, bold: false },
            '-' => upright("−"), '*' => upright("∗"),
            c => upright(c),
        })
    }
}

/// Something laid out. The base line runs through zero, and so does the left edge.
struct Laid { width: f32, up: f32, down: f32, shapes: Vec<Shape> }

impl Laid {
    fn empty() -> Self { Self { width: 0.0, up: 0.0, down: 0.0, shapes: Vec::new() } }
    fn at(mut self, by: Vec2) -> Vec<Shape> { for s in &mut self.shapes { s.translate(by); } self.shapes }
    /// Puts another one next to it.
    fn add(&mut self, other: Self, gap: f32) {
        (self.up, self.down) = (self.up.max(other.up), self.down.max(other.down));
        let (x, width) = (self.width + gap, other.width);
        self.shapes.extend(other.at(vec2(x, 0.0)));
        self.width = x + width;
    }
}

struct Setter<'a> { painter: &'a Painter, color: Color32 }

impl Setter<'_> {
    fn letters(&self, text: &str, slanted: bool, bold: bool, size: f32) -> Laid {
        let family = if bold { super::theme::bold_family() } else { egui::FontFamily::Proportional };
        let format = egui::TextFormat { font_id: FontId::new(size, family), color: self.color, italics: slanted, ..Default::default() };
        let galley = self.painter.layout_job(egui::text::LayoutJob::single_section(text.into(), format));
        let ascent = galley.rows.first().and_then(|r| r.row.glyphs.first()).map_or(size, |g| g.pos.y);
        let width = galley.size().x;
        Laid { width, up: size * 0.76, down: size * 0.22, shapes: vec![Shape::galley(pos2(0.0, -ascent), Arc::clone(&galley), self.color)] }
    }

    fn stroke(&self, size: f32) -> Stroke { Stroke::new((size * 0.055).max(1.0), self.color) }

    fn fence(&self, sign: &str, up: f32, down: f32, size: f32) -> Laid {
        if sign.is_empty() { return Laid { width: size * 0.1, ..Laid::empty() }; }
        // Small ones are letters, tall ones are drawn.
        if up + down < size * 1.35 { return self.letters(sign, false, false, size); }
        let (w, s) = (size * 0.32, self.stroke(size));
        let (top, low, mid) = (-up, down, (down - up) / 2.0);
        let line = |points: Vec<(f32, f32)>| Shape::line(points.into_iter().map(|(x, y)| pos2(x * w, y)).collect(), s);
        let round = |left: bool| line((0..=12).map(|i| { let part = i as f32 / 12.0; let bow = (part * std::f32::consts::PI).sin(); (if left { 0.9 - bow * 0.65 } else { 0.1 + bow * 0.65 }, top + (low - top) * part) }).collect());
        let shapes = match sign {
            "(" => vec![round(true)], ")" => vec![round(false)],
            "[" => vec![line(vec![(0.9, top), (0.3, top), (0.3, low), (0.9, low)])], "]" => vec![line(vec![(0.1, top), (0.7, top), (0.7, low), (0.1, low)])],
            "⌊" => vec![line(vec![(0.3, top), (0.3, low), (0.9, low)])], "⌋" => vec![line(vec![(0.7, top), (0.7, low), (0.1, low)])],
            "⌈" => vec![line(vec![(0.9, top), (0.3, top), (0.3, low)])], "⌉" => vec![line(vec![(0.1, top), (0.7, top), (0.7, low)])],
            "⟨" => vec![line(vec![(0.9, top), (0.2, mid), (0.9, low)])], "⟩" => vec![line(vec![(0.1, top), (0.8, mid), (0.1, low)])],
            "{" => vec![line(vec![(1.0, top), (0.65, top + size * 0.12), (0.6, mid - size * 0.2), (0.15, mid), (0.6, mid + size * 0.2), (0.65, low - size * 0.12), (1.0, low)])],
            "}" => vec![line(vec![(0.0, top), (0.35, top + size * 0.12), (0.4, mid - size * 0.2), (0.85, mid), (0.4, mid + size * 0.2), (0.35, low - size * 0.12), (0.0, low)])],
            "‖" => vec![line(vec![(0.3, top), (0.3, low)]), line(vec![(0.75, top), (0.75, low)])],
            _ => vec![line(vec![(0.5, top), (0.5, low)])],
        };
        Laid { width: w * 1.1, up, down, shapes }
    }

    fn set(&self, node: &Node, size: f32, display: bool) -> Laid {
        let small = (size * 0.72).max(8.5);
        match node {
            Node::Space(em) => Laid { width: em * size, ..Laid::empty() },
            Node::Letters { text, slanted, bold } => {
                let large = matches!(text.as_str(), "∑" | "∏" | "∐" | "∫" | "∬" | "∭" | "∮" | "⋃" | "⋂");
                let mut laid = self.letters(text, *slanted, *bold, if large && display { size * 1.55 } else if large { size * 1.15 } else { size });
                if large && display { for s in &mut laid.shapes { s.translate(vec2(0.0, size * 0.18)); } laid.up -= size * 0.18; laid.down += size * 0.18; }
                laid
            }
            Node::Row(nodes) => {
                let mut out = Laid::empty();
                let mut before = true;
                for node in nodes {
                    let wide = matches!(node, Node::Letters { text, .. } if text.chars().count() == 1 && text.chars().all(|c| "=<>≤≥≠≈≡∼≃≅∝≪≫∈∉∋⊂⊃⊆⊇→←↔⇒⟹⇐⇔⟺↦+−±∓×·÷∗∘⊕⊗⊖∪∩∧∨".contains(c)));
                    let name = matches!(node, Node::Letters { text, slanted: false, .. } if text.len() > 1 && text.is_ascii() && text.chars().all(|c| c.is_ascii_alphabetic()));
                    let comma = matches!(node, Node::Letters { text, .. } if text == "," || text == ";");
                    // A sign at the start belongs to what follows it.
                    let gap = if wide && !before { size * 0.22 } else if name && !before { size * 0.14 } else { 0.0 };
                    out.add(self.set(node, size, display), gap);
                    if (wide && !before) || comma { out.width += size * 0.22; } else if name { out.width += size * 0.14; }
                    before = wide || comma;
                }
                out
            }
            Node::Fraction { above, below, line } => {
                let inner = if display { size * 0.92 } else { small };
                let (a, b) = (self.set(above, inner, false), self.set(below, inner, false));
                let (axis, gap) = (size * 0.27, size * 0.16);
                let width = a.width.max(b.width) + size * 0.24;
                let (up, down) = (axis + gap + a.down + a.up, gap - axis + b.up + b.down);
                let (ax, ay, bx, by) = ((width - a.width) / 2.0, -(axis + gap + a.down), (width - b.width) / 2.0, gap - axis + b.up);
                let mut shapes = a.at(vec2(ax, ay));
                shapes.extend(b.at(vec2(bx, by)));
                if *line { shapes.push(Shape::line_segment([pos2(size * 0.04, -axis), pos2(width - size * 0.04, -axis)], self.stroke(size))); }
                Laid { width, up, down: down.max(0.0), shapes }
            }
            Node::Root { of, power } => {
                let inner = self.set(of, size, display);
                let power = power.as_ref().map(|p| self.set(p, size * 0.55, false));
                let lead = power.as_ref().map_or(0.0, |p| (p.width - size * 0.2).max(0.0));
                let (up, down, hook) = (inner.up + size * 0.16, inner.down, size * 0.55);
                let width = lead + hook + inner.width + size * 0.08;
                let mut shapes = vec![Shape::line(vec![pos2(lead, -up * 0.38), pos2(lead + hook * 0.25, -up * 0.48), pos2(lead + hook * 0.52, down), pos2(lead + hook * 0.92, -up), pos2(width, -up)], self.stroke(size))];
                if let Some(p) = power { let y = -up * 0.55 - p.down; shapes.extend(p.at(vec2(0.0, y))); }
                shapes.extend(inner.at(vec2(lead + hook, 0.0)));
                Laid { width, up: up + size * 0.06, down, shapes }
            }
            Node::Marks { on, up, down, limits } => {
                let mut on = self.set(on, size, display);
                let (up, down) = (up.as_ref().map(|n| self.set(n, small, false)), down.as_ref().map(|n| self.set(n, small, false)));
                if *limits && display {
                    let width = on.width.max(up.as_ref().map_or(0.0, |u| u.width)).max(down.as_ref().map_or(0.0, |d| d.width));
                    let mut out = Laid { width, up: on.up, down: on.down, shapes: Vec::new() };
                    if let Some(u) = up { let (x, y) = ((width - u.width) / 2.0, -(on.up + u.down + size * 0.08)); out.up = u.up - y; out.shapes.extend(u.at(vec2(x, y))); }
                    if let Some(d) = down { let (x, y) = ((width - d.width) / 2.0, on.down + d.up + size * 0.08); out.down = y + d.down; out.shapes.extend(d.at(vec2(x, y))); }
                    let x = (width - on.width) / 2.0;
                    out.shapes.extend(on.at(vec2(x, 0.0)));
                    return out;
                }
                let (x, mut width) = (on.width + size * 0.04, on.width);
                if let Some(u) = up { let y = -(on.up - size * 0.3).max(size * 0.38); width = width.max(x + u.width); on.up = on.up.max(u.up - y); on.shapes.extend(u.at(vec2(x, y))); }
                if let Some(d) = down { let y = (on.down - size * 0.02).max(size * 0.2); width = width.max(x + d.width); on.down = on.down.max(y + d.down); on.shapes.extend(d.at(vec2(x, y))); }
                on.width = width + size * 0.04;
                on
            }
            Node::Fence { open, inner, close } => {
                let inner = self.set(inner, size, display);
                let (up, down) = (inner.up + size * 0.06, inner.down + size * 0.06);
                let mut out = self.fence(open, up, down, size);
                out.add(inner, size * 0.04);
                out.add(self.fence(close, up, down, size), size * 0.04);
                out
            }
            Node::Grid { rows, left } => {
                let cells: Vec<Vec<Laid>> = rows.iter().map(|r| r.iter().map(|c| self.set(c, size * 0.95, false)).collect()).collect();
                let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
                let widths: Vec<f32> = (0..columns).map(|i| cells.iter().filter_map(|r| r.get(i)).map(|c| c.width).fold(0.0, f32::max)).collect();
                let (gap, between) = (size * 0.35, size * if *left { 0.45 } else { 0.8 });
                let height: f32 = cells.iter().map(|r| r.iter().map(|c| c.up).fold(size * 0.7, f32::max) + r.iter().map(|c| c.down).fold(size * 0.2, f32::max)).sum::<f32>() + gap * cells.len().saturating_sub(1) as f32;
                let up = height / 2.0 + size * 0.27;
                let (mut y, mut shapes) = (-up, Vec::new());
                for row in cells {
                    let (above, below) = (row.iter().map(|c| c.up).fold(size * 0.7, f32::max), row.iter().map(|c| c.down).fold(size * 0.2, f32::max));
                    let mut x = 0.0;
                    for (cell, width) in row.into_iter().zip(&widths) { let spare = if *left { 0.0 } else { (width - cell.width) / 2.0 }; shapes.extend(cell.at(vec2(x + spare, y + above))); x += width + between; }
                    y += above + below + gap;
                }
                Laid { width: widths.iter().sum::<f32>() + between * columns.saturating_sub(1) as f32, up, down: height - up, shapes }
            }
            Node::Over { on, mark } => {
                let mut on = self.set(on, size, display);
                let (w, y, s) = (on.width, -on.up - size * 0.1, self.stroke(size));
                let half = (w / 2.0).min(size * 0.3);
                let mid = w / 2.0;
                match mark {
                    '-' => on.shapes.push(Shape::line_segment([pos2(0.0, y), pos2(w, y)], s)),
                    '_' => { let low = on.down + size * 0.04; on.shapes.push(Shape::line_segment([pos2(0.0, low), pos2(w, low)], s)); on.down = low + s.width; return on; }
                    '^' => on.shapes.push(Shape::line(vec![pos2(mid - half, y + size * 0.06), pos2(mid, y - size * 0.06), pos2(mid + half, y + size * 0.06)], s)),
                    '>' => { on.shapes.push(Shape::line_segment([pos2(0.0, y), pos2(w, y)], s)); on.shapes.push(Shape::line(vec![pos2(w - size * 0.14, y - size * 0.09), pos2(w, y), pos2(w - size * 0.14, y + size * 0.09)], s)); }
                    '~' => on.shapes.push(Shape::line((0..=10).map(|i| { let part = i as f32 / 10.0; pos2(mid - half + part * half * 2.0, y - (part * std::f32::consts::TAU).sin() * size * 0.06) }).collect(), s)),
                    _ => for x in if *mark == '.' { vec![mid] } else { vec![mid - size * 0.13, mid + size * 0.13] } { on.shapes.push(Shape::circle_filled(pos2(x, y), size * 0.05, self.color)); },
                }
                on.up += size * 0.2;
                on
            }
        }
    }
}

fn read(tex: &str) -> Node { Reader { rest: tex, deep: 0 }.row(&[]) }

/// Draws a formula, on a line of its own where it asks for that.
pub fn show(ui: &mut Ui, tex: &str, alone: bool, color: Color32) -> egui::Response {
    let size = egui::TextStyle::Body.resolve(ui.style()).size * if alone { 1.2 } else { 1.05 };
    let laid = Setter { painter: ui.painter(), color }.set(&read(tex), size, alone);
    // What is too wide gets smaller instead of being cut off.
    let part = (ui.available_width().max(40.0) / laid.width.max(1.0)).clamp(0.4, 1.0);
    let (rect, response) = ui.allocate_exact_size(vec2(laid.width + 4.0, laid.up + laid.down + 4.0) * part, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tex));
    if ui.is_rect_visible(rect) {
        let start: Pos2 = rect.min + vec2(2.0, 2.0 + laid.up) * part;
        let turn = egui::emath::TSTransform::new(start.to_vec2(), part);
        ui.painter().extend(laid.shapes.into_iter().map(|mut s| { s.transform(turn); s }));
    }
    response.on_hover_text(tex)
}

/// Turns `$a^2$` and `$$…$$` into what others read as formulas. Prices like $5 stay as they are.
pub fn marked(text: &str) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('$') {
        let mark = if rest[at..].starts_with("$$") { "$$" } else { "$" };
        let inner = &rest[at + mark.len()..];
        let end = inner.find(mark).filter(|end| {
            let tex = &inner[..*end];
            !tex.trim().is_empty() && !tex.contains("\n\n") && (mark == "$$" || (!tex.starts_with(char::is_whitespace) && !tex.ends_with(char::is_whitespace) && !tex.ends_with('\\') && !inner[end + 1..].starts_with(|c: char| c.is_ascii_digit())))
        });
        out.push_str(&rest[..at]);
        let Some(end) = end.filter(|_| !rest[..at].ends_with('\\')) else { out.push_str(mark); rest = inner; continue };
        let (tag, tex) = (if mark == "$$" { "div" } else { "span" }, escape(inner[..end].trim()));
        out.push_str(&format!("<{tag} data-mx-maths=\"{tex}\"><code>{tex}</code></{tag}>"));
        rest = &inner[end + mark.len()..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_read() {
        assert_eq!(read("x^2"), Node::Marks { on: Box::new(Node::Letters { text: "x".into(), slanted: true, bold: false }), up: Some(Box::new(upright("2"))), down: None, limits: false });
        assert!(matches!(read(r"\frac{a}{b}"), Node::Fraction { line: true, .. }));
        assert!(matches!(read(r"\sum_{i=1}^n i"), Node::Row(r) if matches!(&r[0], Node::Marks { limits: true, up: Some(_), down: Some(_), .. })));
        assert!(matches!(read(r"\begin{pmatrix}1&2\\3&4\end{pmatrix}"), Node::Fence { inner, .. } if matches!(&*inner, Node::Grid { rows, .. } if rows.len() == 2 && rows[1].len() == 2)));
        assert_eq!(read(r"\nosuch"), upright("\\nosuch"));
    }

    #[test]
    fn nonsense_ends() {
        for text in ["{".repeat(5_000), "}".repeat(5_000), r"\frac".repeat(2_000), "^_".repeat(2_000), r"\left(".repeat(2_000), r"\begin{matrix}".repeat(500), "\\".into(), r"\sqrt[".into(), "a & b".into()] { read(&text); }
    }

    #[test]
    fn every_kind_can_be_drawn() {
        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| for tex in [r"\sqrt[3]{\frac{x_1^2+1}{2}}", r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}", r"\left\{\begin{matrix}1&2\\3&4\end{matrix}\right.", r"\hat a \bar b \vec c \dot d \ddot e \tilde f \underline g", r"\begin{cases}a & b\\ c & d\end{cases}", ""] {
            let size = show(ui, tex, true, Color32::WHITE).rect.size();
            assert!(size.x.is_finite() && size.y.is_finite() && size.y < 200.0, "{tex}: {size:?}");
        });
        output.textures_delta.clear();
    }

    #[test]
    fn dollars_that_are_money_stay() {
        assert_eq!(marked("costs $5 or $6"), "costs $5 or $6");
        assert_eq!(marked("so $a<b$ holds"), "so <span data-mx-maths=\"a&lt;b\"><code>a&lt;b</code></span> holds");
        assert_eq!(marked("$$x^2$$"), "<div data-mx-maths=\"x^2\"><code>x^2</code></div>");
        assert_eq!(marked(r"a \$x$ b"), r"a \$x$ b");
    }
}
