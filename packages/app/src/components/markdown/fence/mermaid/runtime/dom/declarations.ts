export interface Declaration {
  name: string;
  value: string;
  important: boolean;
}

/** The top level parts of `text` between `separator`, which quotes and brackets hide. */
export function splitTopLevel(text: string, separator: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let quote = "";
  let start = 0;
  for (let index = 0; index < text.length; index += 1) {
    const char = text[index];
    if (quote) {
      if (char === "\\") index += 1;
      else if (char === quote) quote = "";
    } else if (char === '"' || char === "'") quote = char;
    else if (char === "(" || char === "[") depth += 1;
    else if (char === ")" || char === "]") depth -= 1;
    else if (char === separator && depth <= 0) {
      parts.push(text.slice(start, index));
      start = index + 1;
    }
  }
  parts.push(text.slice(start));
  return parts;
}

export function parseDeclarations(text: string): Declaration[] {
  const declarations: Declaration[] = [];
  for (const part of splitTopLevel(text, ";")) {
    const colon = part.indexOf(":");
    if (colon < 0) continue;
    const rawName = part.slice(0, colon).trim();
    const name = rawName.startsWith("--") ? rawName : rawName.toLowerCase();
    const rawValue = part.slice(colon + 1).trim();
    const value = rawValue.replace(/\s*!\s*important$/i, "");
    if (!/^-{0,2}[a-z_][\w-]*$/i.test(name) || value === "") continue;
    declarations.push({ name, value, important: value !== rawValue });
  }
  return declarations;
}
