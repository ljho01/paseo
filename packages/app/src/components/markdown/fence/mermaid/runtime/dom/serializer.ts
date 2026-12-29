import { DomComment, DomElement, DomText, HTML_NAMESPACE, type DomNode } from "./nodes";

export const VOID_ELEMENTS = new Set(
  "area base br col embed hr img input link meta param source track wbr".split(" "),
);
/** HTML elements whose text has no markup in it. */
export const RAW_TEXT_ELEMENTS = new Set("script style xmp iframe noembed noframes".split(" "));

const escapeText = (text: string) =>
  text
    .replace(/&/g, "&amp;")
    .replace(/\u00a0/g, "&nbsp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
const escapeAttribute = (text: string) =>
  text
    .replace(/&/g, "&amp;")
    .replace(/\u00a0/g, "&nbsp;")
    .replace(/"/g, "&quot;");

export function serializeChildren(node: DomNode): string {
  let markup = "";
  for (let child = node.firstChild; child; child = child.nextSibling)
    markup += serializeNode(child);
  return markup;
}

export function serializeNode(node: DomNode): string {
  if (node instanceof DomComment) return `<!--${node.data}-->`;
  if (node instanceof DomText) {
    const parent = node.parentElement;
    const raw = parent?.namespaceURI === HTML_NAMESPACE && RAW_TEXT_ELEMENTS.has(parent.localName);
    return raw ? node.data : escapeText(node.data);
  }
  if (!(node instanceof DomElement)) return serializeChildren(node);
  const isHtml = node.namespaceURI === HTML_NAMESPACE;
  let tag = `<${node.localName}`;
  for (const { name, value } of node.attributes) tag += ` ${name}="${escapeAttribute(value)}"`;
  if (isHtml && VOID_ELEMENTS.has(node.localName)) return `${tag}>`;
  return `${tag}>${serializeChildren(node)}</${node.localName}>`;
}
