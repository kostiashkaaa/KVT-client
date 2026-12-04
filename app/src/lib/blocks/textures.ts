// Текстуры темы «Блоки» 16×16: рисуются на canvas при первом включении темы и
// отдаются таблице стилей через переменные CSS на <html> (blocks.css). Случайность —
// своя, с постоянным зерном: картинка одна и та же при каждом запуске.

import { lever, svgUrl } from "./pixels";

type Ctx = CanvasRenderingContext2D;

function rng(seed: number): () => number {
  let s = seed;
  return () => (s = (Math.imul(s, 1664525) + 1013904223) >>> 0) / 4294967296;
}

function anyOf(r: () => number, a: readonly string[]): string {
  return a[Math.floor(r() * a.length)] ?? "#000";
}

function canvas(w: number, h: number): [HTMLCanvasElement, Ctx] | null {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const x = c.getContext("2d");
  return x ? [c, x] : null;
}

const DIRT = ["#7a5233", "#8b5e3c", "#6b4529", "#966a45", "#5c3a22"];
const GRASS = ["#5da83a", "#6cbd45", "#4f9530", "#78c94f"];
const GRASS_NIGHT = ["#3f7d2a", "#4a8c32", "#356b23", "#52973a"];

/** Шум из палитры: камень, земля. */
function noise(pal: readonly string[], seed: number, w = 16, h = 16): [HTMLCanvasElement, Ctx, () => number] | null {
  const cv = canvas(w, h);
  if (!cv) return null;
  const [c, x] = cv;
  const r = rng(seed);
  for (let y = 0; y < h; y++)
    for (let i = 0; i < w; i++) {
      x.fillStyle = anyOf(r, pal);
      x.fillRect(i, y, 1, 1);
    }
  return [c, x, r];
}

/** Бок травяного блока: земля, сверху неровная полоса травы. */
function grassSide(seed: number, grass: readonly string[] = GRASS): HTMLCanvasElement | null {
  const n = noise(DIRT, seed);
  if (!n) return null;
  const [c, x, r] = n;
  for (let i = 0; i < 16; i++) {
    const d = 3 + (r() < 0.35 ? 1 : 0) + (r() < 0.15 ? 1 : 0);
    for (let y = 0; y < d; y++) {
      x.fillStyle = anyOf(r, grass);
      x.fillRect(i, y, 1, 1);
    }
  }
  return c;
}

/** Верх травяного блока. */
function grassTop(seed: number): HTMLCanvasElement | null {
  return noise(GRASS, seed)?.[0] ?? null;
}

/** Травяная кромка поверх карточки: 16×5, снизу неровные «подтёки». */
function grassEdge(pal: readonly string[], seed: number): string | null {
  const cv = canvas(16, 5);
  if (!cv) return null;
  const [c, x] = cv;
  const r = rng(seed);
  for (let i = 0; i < 16; i++) {
    const d = 2 + (r() < 0.5 ? 1 : 0) + (r() < 0.25 ? 1 : 0) + (r() < 0.1 ? 1 : 0);
    for (let y = 0; y < d; y++) {
      x.fillStyle = anyOf(r, pal);
      x.fillRect(i, y, 1, 1);
    }
  }
  return c.toDataURL();
}

/** Десять кадров трещин по 16 px в ряд: камень раскалывается, пока идёт загрузка. */
function cracks(): string | null {
  const cv = canvas(160, 16);
  if (!cv) return null;
  const [c, x] = cv;
  const r = rng(77);
  // Семь трещин по девять шагов из центра.
  const paths = Array.from({ length: 7 }, (_, k) => {
    let px = 8;
    let py = 8;
    return Array.from({ length: 9 }, (_, s): [number, number] => {
      px += Math.round(r() * 2 - 1) * (s % 2 ? 1 : 0) || (r() < 0.5 ? -1 : 1) * (k % 2);
      py += Math.round(r() * 2 - 1);
      px = Math.max(0, Math.min(15, px));
      py = Math.max(0, Math.min(15, py));
      return [px, py];
    });
  });
  x.fillStyle = "rgba(0,0,0,.75)";
  for (let f = 0; f < 10; f++) {
    const len = Math.ceil((f + 1) * 0.9);
    for (const p of paths) for (const [a, b] of p.slice(0, len)) x.fillRect(f * 16 + a, b, 1, 1);
  }
  return c.toDataURL();
}

// Буквы знака KVT, 5×7.
const GLYPH: Record<string, string[]> = {
  K: ["X...X", "X..X.", "X.X..", "XX...", "X.X..", "X..X.", "X...X"],
  V: ["X...X", "X...X", "X...X", "X...X", ".X.X.", ".X.X.", "..X.."],
  T: ["XXXXX", "..X..", "..X..", "..X..", "..X..", "..X..", "..X.."],
};

function eachDot(ch: string, f: (x: number, y: number) => void): void {
  (GLYPH[ch] ?? []).forEach((row, y) => [...row].forEach((p, x) => p === "X" && f(x, y)));
}

/** Копия боковой грани с буквой: обводка на восемь соседей, потом заливка. */
function sideWithLetter(src: HTMLCanvasElement, ch: string): HTMLCanvasElement | null {
  const cv = canvas(16, 16);
  if (!cv) return null;
  const [c, x] = cv;
  x.drawImage(src, 0, 0);
  x.fillStyle = "#3b2414";
  eachDot(ch, (gx, gy) => x.fillRect(6 + gx - 1, 6 + gy - 1, 3, 3));
  x.fillStyle = "#fff3d6";
  eachDot(ch, (gx, gy) => x.fillRect(6 + gx, 6 + gy, 1, 1));
  return c;
}

/** Копия верхней грани с буквой, которая на экране стоит прямо: точка (x, y) буквы
 *  ложится по диагонали текстуры (u = x + y, v = y − x). Тень — на клетку ниже. */
function topWithLetter(src: HTMLCanvasElement, ch: string): HTMLCanvasElement | null {
  const cv = canvas(16, 16);
  if (!cv) return null;
  const [c, x] = cv;
  x.drawImage(src, 0, 0);
  for (const [d, col] of [
    [1, "#24501a"],
    [0, "#ffffff"],
  ] as const) {
    x.fillStyle = col;
    // Две клетки на точку: иначе ромбики касаются только углами и штрих выходит пунктиром.
    eachDot(ch, (gx, gy) => x.fillRect(2 + gx + gy + d, 5 + gy - gx + d, 2, 1));
  }
  return c;
}

/** Изометрический куб в масштабе s: грань — текстура 16×16, ширина куба 32·s. */
function isoCube(top: HTMLCanvasElement, left: HTMLCanvasElement, right: HTMLCanvasElement, s: number): string | null {
  const cv = canvas(Math.round(32 * s), Math.round(35 * s));
  if (!cv) return null;
  const [c, x] = cv;
  x.imageSmoothingEnabled = false;
  const face = (img: HTMLCanvasElement, m: number[], shade: number) => {
    const [a = 0, b = 0, cc = 0, d = 0, e = 0, f = 0] = m;
    x.setTransform(a * s, b * s, cc * s, d * s, e * s, f * s);
    x.drawImage(img, 0, 0);
    if (shade) {
      x.fillStyle = `rgba(0,0,0,${shade})`;
      x.fillRect(0, 0, 16, 16);
    }
  };
  face(top, [1, 0.5, -1, 0.5, 16, 0], 0);
  face(left, [1, 0.5, 0, 1.125, 0, 8], 0.2);
  face(right, [1, -0.5, 0, 1.125, 16, 16], 0.38);
  return c.toDataURL();
}

const cubes = new Map<number, string>();

/** Знак KVT: травяной блок, на левой грани K, сверху V, на правой T. */
export function kvtCubeUrl(scale: number): string | null {
  const ready = cubes.get(scale);
  if (ready) return ready;
  const top = grassTop(5);
  const side = grassSide(6);
  if (!top || !side) return null;
  const t = topWithLetter(top, "V");
  const l = sideWithLetter(side, "K");
  const r = sideWithLetter(side, "T");
  if (!t || !l || !r) return null;
  const url = isoCube(t, l, r, scale);
  if (url) cubes.set(scale, url);
  return url;
}

let installed = false;

/** Ставит текстуры на <html> переменными CSS. Повторный вызов ничего не делает. */
export function installBlockTextures(root: HTMLElement): void {
  if (installed) return;
  installed = true;
  const vars: Record<string, string | null | undefined> = {
    "--blk-edge-day": grassEdge(GRASS, 61),
    "--blk-edge-night": grassEdge(GRASS_NIGHT, 61),
    "--blk-ground-day": grassSide(31)?.toDataURL(),
    "--blk-ground-night": grassSide(31, GRASS_NIGHT)?.toDataURL(),
    "--blk-stone": noise(["#8a8a8a", "#7a7a7a", "#969696", "#6c6c6c", "#a0a0a0"], 23)?.[0].toDataURL(),
    "--blk-crack": cracks(),
  };
  for (const [name, url] of Object.entries(vars)) if (url) root.style.setProperty(name, `url(${url})`);
  root.style.setProperty("--blk-lever-off", svgUrl(lever(false)));
  root.style.setProperty("--blk-lever-on", svgUrl(lever(true)));
}
