import { parseDeclarations, type Declaration } from "./declarations";
import type { DomElement } from "./nodes";

const toProperty = (name: string) =>
  name.startsWith("--") ? name : name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);

/** `element.style`: the style attribute as declarations. */
export class InlineStyle {
  private parsed: Declaration[] | null = null;

  constructor(private readonly element: DomElement) {
    // Mermaid and its libraries also write `style.textAlign = "center"`.
    return new Proxy(this, {
      get: (target, name) => {
        if (typeof name !== "string" || name in target) return Reflect.get(target, name, target);
        return target.getPropertyValue(toProperty(name));
      },
      set: (target, name, value) => {
        if (typeof name !== "string" || name in target) {
          return Reflect.set(target, name, value, target);
        }
        target.setProperty(toProperty(name), value);
        return true;
      },
    });
  }

  get declarations(): readonly Declaration[] {
    this.parsed ??= parseDeclarations(this.element.getAttribute("style") ?? "");
    return this.parsed;
  }
  get length(): number {
    return this.declarations.length;
  }
  get cssText(): string {
    return this.element.getAttribute("style") ?? "";
  }
  set cssText(text: string) {
    this.element.setAttribute("style", text);
  }

  getPropertyValue(name: string): string {
    return this.declarations.findLast((declaration) => declaration.name === name)?.value ?? "";
  }
  getPropertyPriority(name: string): string {
    const found = this.declarations.findLast((declaration) => declaration.name === name);
    return found?.important ? "important" : "";
  }
  setProperty(name: string, value: unknown, priority = ""): void {
    const text = value === null || value === undefined ? "" : String(value);
    const kept = this.declarations.filter((declaration) => declaration.name !== name);
    if (text !== "") kept.push({ name, value: text, important: priority === "important" });
    this.write(kept);
  }
  removeProperty(name: string): string {
    const value = this.getPropertyValue(name);
    this.setProperty(name, "");
    return value;
  }
  toString(): string {
    return this.cssText;
  }

  attributeChanged(): void {
    this.parsed = null;
  }

  private write(declarations: Declaration[]): void {
    const text = declarations.map(
      ({ name, value, important }) => `${name}: ${value}${important ? " !important" : ""};`,
    );
    this.element.setAttribute("style", text.join(" "));
  }
}
