// Превью добавления подписки: ручные ключи попадают в одну группу, имя берётся из
// ссылки. Плохие данные (испорченная процент-кодировка) не должны ломать добавление.

import { describe, expect, it } from "vitest";
import { previewAdd, previewData } from "./preview";

/** Ручная группа (в неё попадают ключи) и последний добавленный сервер. */
function lastManualName(): string {
  const group = previewData().find((g) => !g.byUrl);
  expect(group).toBeTruthy();
  const server = group!.servers.at(-1);
  expect(server).toBeTruthy();
  return server!.name;
}

describe("previewAdd", () => {
  it("имя из ссылки раскодируется и добавляется в ручную группу", () => {
    const added = previewAdd("vless://uuid@example.com:443#%D0%A0%D0%BE%D1%81");
    expect(added.servers).toBe(1);
    const group = previewData().find((g) => g.id === added.group);
    expect(group?.servers.at(-1)?.key).toBe(added.first);
    expect(lastManualName()).toBe("Рос");
  });

  it("без имени — нумерованное «Сервер N»", () => {
    previewAdd("trojan://password@example.com:443");
    expect(lastManualName()).toBe("Сервер 1");
  });

  it("испорченная кодировка не ломает добавление — имя остаётся как есть", () => {
    const added = previewAdd("vless://uuid@example.com:443#Bad%2Name%");
    expect(added.servers).toBe(1);
    expect(lastManualName()).toBe("Bad%2Name%");
  });

  it("строки без «://» не добавляются", () => {
    const added = previewAdd("просто текст\nбез ссылок");
    expect(added.servers).toBe(0);
    expect(added.first).toBeNull();
  });
});
