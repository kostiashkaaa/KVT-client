/** Один опрос за раз. Действие пользователя отменяет ещё не применённый ответ. */
export function statusPoll() {
  let generation = 0;
  let running = false;
  return {
    invalidate() {
      generation++;
    },
    async run<T>(load: () => Promise<T>, apply: (result: T) => void) {
      if (running) return;
      running = true;
      const started = generation;
      try {
        const value = await load();
        if (generation === started) apply(value);
      } finally {
        running = false;
      }
    },
  };
}
