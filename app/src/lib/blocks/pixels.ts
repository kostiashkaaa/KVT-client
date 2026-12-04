// Пиксельные рисунки темы «Блоки»: карта символов (одна строка — один ряд пикселей,
// «.» — прозрачный) и палитра к ней. Всё рисуется здесь, без чужих картинок.

export type Palette = Record<string, string>;
export type Sprite = { map: string; colors: Palette };
export type Rect = { x: number; y: number; fill: string };

/** Разбирает карту в список закрашенных клеток. */
export function cells(sprite: Sprite): { w: number; h: number; rects: Rect[] } {
  const rows = sprite.map
    .trim()
    .split("\n")
    .map((s) => s.trim());
  const rects = rows.flatMap((row, y) =>
    [...row].flatMap((ch, x): Rect[] => {
      const fill = ch === "." ? undefined : sprite.colors[ch];
      return fill ? [{ x, y, fill }] : [];
    }),
  );
  return { w: rows[0]?.length ?? 0, h: rows.length, rects };
}

/** SVG-картинка для CSS (`url(...)`): рычаги, кромки и прочее, что рисует таблица стилей. */
export function svgUrl(sprite: Sprite): string {
  const { w, h, rects } = cells(sprite);
  const body = rects.map((r) => `<rect x="${r.x}" y="${r.y}" width="1.02" height="1.02" fill="${r.fill}"/>`).join("");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" shape-rendering="crispEdges">${body}</svg>`;
  return `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
}

const OUT = "#1a1a1a";

// Сфера опыта — кнопка подключения: серая и маленькая выключенной, зелёная и большая
// при подключении.
export const ORB_MAP = `
....oooo....
..ooyyyyoo..
.oyywwyyyyo.
.oywwyyyyyo.
oyyyyyyyyggo
oyyyyyyyyggo
oyyyyyyyggGo
oyyyyyyggGGo
.oyyyyggGGo.
.ogggggGGGo.
..ooGGGGoo..
....oooo....`;
export const ORB_GREEN: Palette = { o: "#2f6b10", y: "#c8f560", g: "#7fd63a", G: "#4fa61e", w: "#ffffff" };
export const ORB_GRAY: Palette = { o: "#3a3a3a", y: "#a8a8a8", g: "#8a8a8a", G: "#6e6e6e", w: "#e0e0e0" };

/** Щит: режим VPN — весь трафик под защитой. */
const SHIELD: Sprite = {
  map: `
iiiiiiiiii
iwwWwwWwwi
iwwWwwWwwi
iwwWwwWwwi
iwwWbbWwwi
iwwWbbWwwi
iwwWwwWwwi
.iwWwwWwi.
.iwWwwWwi.
..iwwwwi..
...iiii...`,
  colors: { i: "#a3a9ae", w: "#b07a3a", W: "#7d5226", b: "#e3e6e9" },
};

/** Стена со стрелкой сквозь неё: zapret обходит блокировку. */
const WALL: Sprite = {
  map: `
..ssss....
..sSss....
..ssss.a..
........a.
aaaaaaaaaa
........a.
..ssss.a..
..sSss....
..ssss....
..........`,
  colors: { s: "#9a9a9a", S: "#6e6e6e", a: "#4ade80" },
};

/** Карта: подписки — список мест, куда можно подключиться. */
const MAP: Sprite = {
  map: `
##########
#pppppppp#
#pggppbbp#
#pgggpbbp#
#ppgrppbp#
#pbbpggrp#
#pbbpgggp#
#prppggpp#
#pppppppp#
##########`,
  colors: { "#": "#6b4a2a", p: "#e8d9a8", g: "#6aa84f", b: "#5b8fd6", r: "#d63a2a" },
};

const HOME: Sprite = {
  map: `
....##....
...#rr#...
..#rrrr#..
.#rrrrrr#.
##########
.#wwwwww#.
.#w##www#.
.#w##w#w#.
.#w##www#.
.########.`,
  colors: { "#": OUT, r: "#c0392b", w: "#e8d3a0" },
};

/** Указатель: маршрутизация. */
const SIGN: Sprite = {
  map: `
....##....
.#######..
.#wwwww##.
.#######..
....##....
..#######.
.##wwwww#.
..#######.
....##....
....##....`,
  colors: { "#": "#3b2a18", w: "#c99a5a" },
};

/** Лупа: проверка. */
const LENS: Sprite = {
  map: `
..####....
.#gggg#...
#gw.ggg#..
#g....g#..
#g....g#..
.#gggg#...
..####b...
......bb..
.......bb.
........b.`,
  colors: { "#": OUT, g: "#9ad8ff", w: "#ffffff", b: "#8a5a2b" },
};

/** Книга: журнал. */
const BOOK: Sprite = {
  map: `
..........
.########.
.#rrrrrr#.
.#rwwwwr#.
.#rrrrrr#.
.#rwwwrr#.
.#rrrrrr#.
.########.
.#pppppp#.
.########.`,
  colors: { "#": OUT, r: "#7a2b8f", w: "#ffd84a", p: "#f2ecdc" },
};

/** Наковальня: настройки. */
const ANVIL: Sprite = {
  map: `
..........
.########.
.#iiiiii#.
.########.
...#ii#...
...#ii#...
..##ii##..
.#iiiiii#.
.########.
..........`,
  colors: { "#": OUT, i: "#9aa0a6" },
};

/** Травяной блок: путь «напрямую», мимо VPN. */
const GRASS_BLOCK: Sprite = {
  map: `
gggggggg
gGgggGgg
dgddgdgd
dddDdddd
ddDddddD
dDddddDd
ddddDddd
dDdddddd`,
  colors: { g: "#5fae3a", G: "#86d356", d: "#8a5a36", D: "#6e4527" },
};

export const SPRITES = {
  home: HOME,
  map: MAP,
  sign: SIGN,
  wall: WALL,
  lens: LENS,
  book: BOOK,
  anvil: ANVIL,
  shield: SHIELD,
  grass: GRASS_BLOCK,
} satisfies Record<string, Sprite>;

export type SpriteName = keyof typeof SPRITES;

/** Рычаг вместо переключателя: ручка слева — выключено, справа — включено. */
const LEVER_OFF = `
...KKKK...........
...KkkK...........
...KKKKs..........
......sS..........
.......sS.........
........sS........
...bbbbbbbbbbbb...
..bcCcccccccCccb..
..bccccccccccccb..
..bcccCcccccccCb..
...bbbbbbbbbbbb...`;
const LEVER_ON = `
...........KKKK...
...........KkkK...
..........sKKKK...
..........sS......
.........sS.......
........sS........
...bbbbbbbbbbbb...
..bcCcccccccCccb..
..bcggggggggggcb..
..bcccCcccccccCb..
...bbbbbbbbbbbb...`;

export function lever(on: boolean): Sprite {
  return {
    map: on ? LEVER_ON : LEVER_OFF,
    colors: {
      K: "#1a1a1a",
      k: on ? "#4ade80" : "#a0a0a0",
      s: "#a0703a",
      S: "#6b4423",
      b: "#2e2e2e",
      c: "#8d8d8d",
      C: "#767676",
      g: "#4ade80",
    },
  };
}
