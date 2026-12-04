// Звук достижения темы «Блоки»: свой короткий перезвон — четыре ноты вверх,
// синтез в WebAudio, без чужих звуковых файлов.

let ctx: AudioContext | null = null;

export function chime(): void {
  try {
    ctx ??= new AudioContext();
    const ac = ctx;
    // Окно могло ещё не получить ни одного нажатия (подключили из трея): тогда
    // WebView держит звук на паузе, и перезвон просто не прозвучит.
    void ac.resume().catch(() => {});
    const t0 = ac.currentTime + 0.03;
    const notes = [
      [784, 0, 0.22],
      [988, 0.09, 0.22],
      [1175, 0.18, 0.22],
      [1568, 0.3, 0.7],
    ] as const;
    const voices = [
      ["triangle", 0.16, 1],
      ["sine", 0.05, 2],
    ] as const;
    for (const [freq, dt, len] of notes) {
      for (const [type, vol, mul] of voices) {
        const osc = ac.createOscillator();
        const gain = ac.createGain();
        osc.type = type;
        osc.frequency.value = freq * mul;
        gain.gain.setValueAtTime(0, t0 + dt);
        gain.gain.linearRampToValueAtTime(vol, t0 + dt + 0.012);
        gain.gain.exponentialRampToValueAtTime(0.0008, t0 + dt + len);
        osc.connect(gain).connect(ac.destination);
        osc.start(t0 + dt);
        osc.stop(t0 + dt + len + 0.05);
      }
    }
  } catch {
    // Звука нет (нет устройства вывода) — достижение покажется молча.
  }
}
