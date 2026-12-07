import { afterEach, describe, expect, it } from "vitest";
import { defaultZapret, formatBytes, formatElapsed, strategyFor, strategyTitle, stripGamePort, validGameHost, withStrategy } from "./api";
import { count, plural, setLang } from "./i18n";
import { tidy } from "./typography";

const NBSP = " ";

afterEach(() => setLang("ru"));

describe("formatElapsed", () => {
  it("минуты и секунды, часы — когда есть", () => {
    expect(formatElapsed(0)).toBe("0:00");
    expect(formatElapsed(42)).toBe("0:42");
    expect(formatElapsed(725)).toBe("12:05");
    expect(formatElapsed(4325)).toBe("1:12:05");
  });

  it("отрицательное и дробное не ломают строку", () => {
    expect(formatElapsed(-5)).toBe("0:00");
    expect(formatElapsed(59.9)).toBe("0:59");
  });
});

describe("formatBytes", () => {
  // Число и единица — через неразрывный пробел.
  it("по-русски — с запятой", () => {
    expect(formatBytes(512)).toBe(`512${NBSP}Б`);
    expect(formatBytes(84 * 1024 * 1024)).toBe(`84,0${NBSP}МБ`);
    expect(formatBytes(1.24 * 1024 ** 3)).toBe(`1,24${NBSP}ГБ`);
  });

  it("по-английски — с точкой и своими единицами", () => {
    setLang("en");
    expect(formatBytes(1.24 * 1024 ** 3)).toBe(`1.24${NBSP}GB`);
    expect(formatBytes(999)).toBe(`999${NBSP}B`);
  });

  it("больше терабайта остаётся в терабайтах", () => {
    expect(formatBytes(5000 * 1024 ** 4)).toBe(`5000${NBSP}ТБ`);
  });

  it("меньше килобайта — в байтах, а не «0,98 КБ»", () => {
    expect(formatBytes(999)).toBe(`999${NBSP}Б`);
    expect(formatBytes(1000)).toBe(`1000${NBSP}Б`);
    expect(formatBytes(1023)).toBe(`1023${NBSP}Б`);
    expect(formatBytes(1024)).toBe(`1,00${NBSP}КБ`);
  });
});

describe("plural и count", () => {
  const ru: [string, string, string] = ["сервер", "сервера", "серверов"];
  const en: [string, string] = ["server", "servers"];

  it("русские формы, включая 11–14", () => {
    const cases: [number, string][] = [
      [1, "сервер"],
      [2, "сервера"],
      [5, "серверов"],
      [11, "серверов"],
      [12, "серверов"],
      [21, "сервер"],
      [22, "сервера"],
      [111, "серверов"],
      [0, "серверов"],
    ];
    for (const [n, word] of cases) expect(plural(n, ru, en), String(n)).toBe(word);
  });

  it("английские формы и count", () => {
    setLang("en");
    expect(count(1, ru, en)).toBe("1 server");
    expect(count(3, ru, en)).toBe("3 servers");
    expect(count(-1, ru, en)).toBe("-1 server");
  });
});

describe("стратегия zapret", () => {
  it("для сети — подобранная, иначе выбранная, иначе основная", () => {
    const z = { ...defaultZapret(), strategy: null, byNetwork: { home: "general (ALT4)" } };
    expect(strategyFor(z, "home")).toBe("general (ALT4)");
    expect(strategyFor(z, "cafe")).toBe("general");
    expect(strategyFor({ ...z, strategy: "general (ALT2)" }, "cafe")).toBe("general (ALT2)");
    expect(strategyFor({ ...z, strategy: "general (ALT2)" }, null)).toBe("general (ALT2)");
  });

  it("у режима «Только для игр» свои подобранные стратегии", () => {
    const z = { ...defaultZapret(), strategy: null, byNetwork: { home: "general (ALT4)" }, gamesByNetwork: { home: "general (ALT9)" } };
    expect(strategyFor(z, "home")).toBe("general (ALT4)");
    const games = { ...z, gamesOnly: true };
    expect(strategyFor(games, "home")).toBe("general (ALT9)");
    // Ручной выбор в режиме игр забывает подбор для игр, подбор для сервисов остаётся.
    const chosen = withStrategy(games, "general (ALT2)", "home");
    expect(chosen.gamesByNetwork).toEqual({});
    expect(chosen.byNetwork).toEqual({ home: "general (ALT4)" });
    expect(strategyFor(chosen, "home")).toBe("general (ALT2)");
    expect(withStrategy(z, "general (ALT2)", "home").byNetwork).toEqual({});
  });

  it("адрес сервера игры: IP, подсеть или домен", () => {
    for (const ok of ["1.2.3.4", "10.0.0.0/8", "2001:db8::1", "2001:db8::/32", "eu.game.example"]) {
      expect(validGameHost(ok), ok).toBe(true);
    }
    const bad = ["0.0.0.0/0", "::/0", "1.2.3.256", "1.2.3.4/33", ":::::", "localhost", "-a.com", "a b.com", "x.com/../a", "1.2.3.4\n0.0.0.0/1"];
    for (const b of bad) expect(validGameHost(b), b).toBe(false);
  });

  it("порт срезается с адреса игры, IPv6 — в скобках", () => {
    expect(stripGamePort("1.2.3.4:27015")).toBe("1.2.3.4");
    expect(stripGamePort("eu.game.example:443")).toBe("eu.game.example");
    expect(stripGamePort("[2001:db8::1]:27015")).toBe("2001:db8::1");
    expect(stripGamePort("[2001:db8::1]")).toBe("2001:db8::1");
    // Голый IPv6 не трогается — это не «хост с портом».
    expect(stripGamePort("2001:db8::1")).toBe("2001:db8::1");
    expect(stripGamePort("example.com")).toBe("example.com");
    expect(stripGamePort("1.2.3.4:")).toBe("1.2.3.4:");
  });

  it("название без «general»", () => {
    expect(strategyTitle("general (ALT4)")).toBe("ALT4");
    expect(strategyTitle("general")).toBe("Основная");
    expect(strategyTitle("discord")).toBe("discord");
    setLang("en");
    expect(strategyTitle("general")).toBe("Main");
  });
});

describe("типографика", () => {
  it("предлог и число не отрываются, тире не начинает строку", () => {
    expect(tidy("в сети")).toBe(`в${NBSP}сети`);
    expect(tidy("скачано 200 КБ")).toBe(`скачано 200${NBSP}КБ`);
    expect(tidy("VPN — подключён")).toBe(`VPN${NBSP}— подключён`);
    expect(tidy("работает ли сайт")).toBe(`работает${NBSP}ли сайт`);
  });

  it("английский текст не меняется", () => {
    expect(tidy("Connect to a server")).toBe("Connect to a server");
  });
});
