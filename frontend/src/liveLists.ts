// #1473: lists a bot can change behind the person's back (channels, spaces) are read again when its action lands,
// so the sidebar and space switcher catch up without a reload.
import { changesChannels, changesSpaces } from './botActions';

export type Reloader = { schedule: () => void; cancel: () => void };

/**
 * Loads a list again shortly after `schedule()`: a burst of events shares one load, and a late reply never
 * overwrites a newer one. A failed load leaves the list on screen as it was; the next change or a reload tries again.
 */
export function debouncedReload<T>(load: () => Promise<T>, apply: (value: T) => void, delayMs = 150): Reloader {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let seq = 0;
  return {
    schedule() {
      if (timer) clearTimeout(timer);
      timer = setTimeout(async () => {
        timer = null;
        const mine = ++seq;
        try {
          const value = await load();
          if (mine === seq) apply(value);
        } catch {
          /* the next change or a reload brings it */
        }
      }, delayMs);
    },
    cancel() {
      if (timer) clearTimeout(timer);
      timer = null;
      seq++;
    },
  };
}

/** Schedules the channel and space reloads a live event calls for. */
export function reloadListsFor(type: string, data: unknown, lists: { channels: Reloader; spaces: Reloader }): void {
  if (changesChannels(type, data)) lists.channels.schedule();
  if (changesSpaces(type, data)) lists.spaces.schedule();
}
