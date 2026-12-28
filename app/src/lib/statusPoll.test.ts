import { expect, it, vi } from "vitest";
import { statusPoll } from "./statusPoll";

it("не накладывает опросы и отбрасывает ответ после отключения", async () => {
  const poll = statusPoll();
  let resolve!: (value: string) => void;
  const read = vi.fn(() => new Promise<string>((done) => (resolve = done)));
  const apply = vi.fn();
  const first = poll.run(read, apply);
  await poll.run(read, apply);
  expect(read).toHaveBeenCalledTimes(1);
  poll.invalidate();
  resolve("connected");
  await first;
  expect(apply).not.toHaveBeenCalled();
  await poll.run(async () => "disconnected", apply);
  expect(apply).toHaveBeenCalledExactlyOnceWith("disconnected");
});

it("ошибка чтения не блокирует следующий опрос", async () => {
  const poll = statusPoll();
  const apply = vi.fn();
  await expect(poll.run(async () => { throw new Error("offline"); }, apply)).rejects.toThrow("offline");
  await poll.run(async () => 1, apply);
  expect(apply).toHaveBeenCalledWith(1);
});
