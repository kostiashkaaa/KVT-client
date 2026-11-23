// Что открыто на странице «Подписки». Одно на все карточки: открыть подтверждение
// или форму у одной подписки значит закрыть у другой — как было, пока
// всё это жило в одном компоненте.

export class ListUi {
  /** Подписка, удаление которой ждёт подтверждения. */
  confirmRemove = $state<string | null>(null);
  /** Подписка, у которой открыты «Расширенные». */
  advanced = $state<string | null>(null);
  /** Ключ, который сейчас редактируется. */
  editing = $state<string | null>(null);
  /** Ключ, удаление которого ждёт подтверждения. */
  confirmKey = $state<string | null>(null);
  /** Список серверов подписки: открыт или свёрнут, как выбрал пользователь. */
  private servers = $state<Record<string, boolean>>({});

  /** Открыт ли список серверов; пока пользователь не выбирал — как `byDefault`. */
  serversOpen(id: string, byDefault: boolean): boolean {
    return this.servers[id] ?? byDefault;
  }

  toggleServers(id: string, byDefault: boolean) {
    this.servers[id] = !this.serversOpen(id, byDefault);
  }
}
