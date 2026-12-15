//! The action's print: the cycle's screenshot with the target box and the click point drawn.

use hcc_protocolo::Rect;
use image::{ImageFormat, Rgba, RgbaImage};

const COR: Rgba<u8> = Rgba([230, 30, 30, 255]);

/// Screen point `(x, y)` lands on image pixel `((x - origem.0) * escala, (y - origem.1) * escala)`.
pub fn anotar(tela: &[u8], caixa: Option<Rect>, ponto: Option<(i32, i32)>, origem: (i32, i32), escala: f64) -> Result<Vec<u8>, String> {
    let mut img = image::load_from_memory(tela).map_err(|e| e.to_string())?.to_rgba8();
    let para = |x: i32, y: i32| (((f64::from(x - origem.0)) * escala).round() as i64, ((f64::from(y - origem.1)) * escala).round() as i64);
    if let Some(r) = caixa {
        let ((x0, y0), (x1, y1)) = (para(r.0, r.1), para(r.2, r.3));
        // Two pixels wide, so it shows on a phone too.
        for d in 0..2 {
            for x in x0..=x1 {
                pintar(&mut img, x, y0 + d);
                pintar(&mut img, x, y1 - d);
            }
            for y in y0..=y1 {
                pintar(&mut img, x0 + d, y);
                pintar(&mut img, x1 - d, y);
            }
        }
    }
    if let Some((x, y)) = ponto {
        let (cx, cy) = para(x, y);
        for dx in -3..=3_i64 {
            for dy in -3..=3_i64 {
                if dx * dx + dy * dy <= 9 {
                    pintar(&mut img, cx + dx, cy + dy);
                }
            }
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(png)
}

/// A coarse grayscale grid of a print, or of `recorte` (image pixels) in it: with an empty tree it is the only way to
/// tell a new screen from one already seen.
#[derive(Clone)]
pub struct Miniatura(Vec<u8>);

const GRADE: (u32, u32) = (64, 36);
/// A cell changed past this many gray levels; a screen is another one from this many cells (a clock or a blinking
/// caret changes one or two).
const DIFERENCA: u8 = 10;
const CELULAS: usize = 4;

pub fn miniatura(png: &[u8], recorte: Option<(u32, u32, u32, u32)>) -> Option<Miniatura> {
    let img = image::load_from_memory(png).ok()?;
    let img = match recorte {
        Some((x0, y0, x1, y1)) => {
            let (x1, y1) = (x1.min(img.width()), y1.min(img.height()));
            if x1 <= x0 || y1 <= y0 { return None; }
            img.crop_imm(x0, y0, x1 - x0, y1 - y0)
        }
        None => img,
    };
    Some(Miniatura(img.thumbnail_exact(GRADE.0, GRADE.1).to_luma8().into_raw()))
}

impl Miniatura {
    pub fn parecida(&self, outra: &Miniatura) -> bool {
        self.0.len() == outra.0.len() && self.0.iter().zip(&outra.0).filter(|(a, b)| a.abs_diff(**b) > DIFERENCA).count() < CELULAS
    }
}

fn pintar(img: &mut RgbaImage, x: i64, y: i64) {
    pintar_com(img, x, y, COR);
}

fn pintar_com(img: &mut RgbaImage, x: i64, y: i64, cor: Rgba<u8>) {
    if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) && x < img.width() && y < img.height() {
        img.put_pixel(x, y, cor);
    }
}

/// Names and colors of the boxes `caixas` draws, in order.
pub const CORES: [(&str, Rgba<u8>); 6] = [("red", Rgba([230, 30, 30, 255])), ("blue", Rgba([30, 90, 255, 255])),
    ("green", Rgba([20, 200, 60, 255])), ("orange", Rgba([255, 150, 0, 255])), ("magenta", Rgba([230, 0, 230, 255])),
    ("cyan", Rgba([0, 220, 230, 255]))];

/// The print with each rect outlined, three pixels wide, in the color of its place in `CORES`.
pub fn caixas(tela: &[u8], rects: &[Rect], origem: (i32, i32), escala: f64) -> Result<Vec<u8>, String> {
    let mut img = image::load_from_memory(tela).map_err(|e| e.to_string())?.to_rgba8();
    let para = |x: i32, y: i32| (((f64::from(x - origem.0)) * escala).round() as i64, ((f64::from(y - origem.1)) * escala).round() as i64);
    for (r, (_, cor)) in rects.iter().zip(CORES) {
        let ((x0, y0), (x1, y1)) = (para(r.0, r.1), para(r.2, r.3));
        for d in -1..2 {
            for x in x0 - 1..=x1 + 1 {
                pintar_com(&mut img, x, y0 - 1 + d, cor);
                pintar_com(&mut img, x, y1 + 1 + d, cor);
            }
            for y in y0 - 1..=y1 + 1 {
                pintar_com(&mut img, x0 - 1 + d, y, cor);
                pintar_com(&mut img, x1 + 1 + d, y, cor);
            }
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(png)
}
