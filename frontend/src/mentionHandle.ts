/**
 * The word a bot called `name` is @mentioned by: its words joined, each word after the first starting with a
 * capital ("Shop helper" → "ShopHelper", "data  bot" → "dataBot"). A name without spaces is its own handle.
 * Mirrors the server's `mention_handle` (src/router/tags.rs); matching stays case-insensitive.
 */
export function mentionHandle(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  return words
    .map((w, i) => {
      if (i === 0) return w;
      const chars = Array.from(w);
      return chars[0].toUpperCase() + chars.slice(1).join('');
    })
    .join('');
}
