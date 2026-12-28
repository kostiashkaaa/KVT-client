import { describe, expect, it } from "vitest";
import type { Outcome, QuickResult, ServerSummary } from "./api";
import { isExpired, isWorkingServer, sortServers } from "./serverCells";

const srv = (key: string): ServerSummary => ({
  key,
  name: key,
  flag: null,
  protocol: "vless",
  transport: "tcp",
  security: "reality",
  core: "xray",
  sameAs: null,
});

it("пропускает проверки с момента истечения подписки, сохраняя бессрочные ключи", () => {
  expect(isExpired(null, 1000)).toBe(false);
  expect(isExpired(1, 999)).toBe(false);
  expect(isExpired(1, 1000)).toBe(true);
  expect(isExpired(1, 1001)).toBe(true);
});

describe("sortServers", () => {
  const list = [srv("a"), srv("b"), srv("c"), srv("d"), srv("e"), srv("f")];
  const results: Record<string, QuickResult> = {
    a: { kind: "unreachable" },
    b: { kind: "reachable", latency_ms: 180 },
    d: { kind: "reachable", latency_ms: 45 },
    f: { kind: "not_applicable" },
  };
  const outcomes: Record<string, Outcome> = {
    b: { kind: "checked", verdict: "works", latency_ms: 210 },
    c: { kind: "checked", verdict: "slow", latency_ms: 90 },
    e: { kind: "checked", verdict: "data_frozen", latency_ms: null },
  };

  it("default сохраняет порядок подписки", () => {
    expect(sortServers(list, "default", outcomes, results).map((s) => s.key)).toEqual(["a", "b", "c", "d", "e", "f"]);
  });

  it("ping ставит доступные с меньшей задержкой выше, затем непроверенные и в конце сбои", () => {
    expect(sortServers(list, "ping", outcomes, results).map((s) => s.key)).toEqual(["d", "c", "b", "f", "a", "e"]);
  });

  it("result ставит «работает» выше «медленно» и обычного пинга, а заморозку выше недоступных", () => {
    expect(sortServers(list, "result", outcomes, results).map((s) => s.key)).toEqual(["b", "c", "d", "f", "e", "a"]);
  });

  it("isWorkingServer оставляет рабочие, медленные и доступные по пингу", () => {
    expect(isWorkingServer("b", outcomes, results)).toBe(true);
    expect(isWorkingServer("c", outcomes, results)).toBe(true);
    expect(isWorkingServer("d", outcomes, results)).toBe(true);
    expect(isWorkingServer("a", outcomes, results)).toBe(false);
    expect(isWorkingServer("e", outcomes, results)).toBe(false);
    expect(isWorkingServer("f", outcomes, results)).toBe(false);
    expect(isWorkingServer("unknown", outcomes, results)).toBe(false);
  });
});
