// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { createRef } from "react";
import type { TextInputProps } from "react-native";
import { afterEach, describe, expect, it, vi } from "vitest";
import { EditingTextInput } from "./text-input.gpui";
import type { EditingTextInputHandle, EditingTextInputProps } from "./types";

type HostProps = Omit<TextInputProps, "onPaste"> & {
  onPaste?: (event: { nativeEvent: object }) => string | null | undefined;
};

/** The runtime's `TextInput`: what it was last given, and the writes it was sent. */
const host = vi.hoisted(() => ({
  props: {} as Record<string, unknown>,
  mounts: 0,
  writes: [] as unknown[],
}));

vi.mock("react-native", async () => {
  const { forwardRef, useEffect, useImperativeHandle } = await import("react");
  return {
    TextInput: forwardRef<unknown, HostProps>(function HostInput(props, ref) {
      host.props = props;
      useEffect(() => {
        host.mounts += 1;
      }, []);
      useImperativeHandle(ref, () => ({
        replaceText: (...write: unknown[]) => host.writes.push(write),
        setSelection: (...write: unknown[]) => host.writes.push(write),
      }));
      return null;
    }),
  };
});

vi.mock("@/hooks/native-user-activity", () => ({ reportNativeUserActivity: () => {} }));

afterEach(() => {
  cleanup();
  host.mounts = 0;
  host.writes = [];
});

function renderInput(props: EditingTextInputProps = {}) {
  const ref = createRef<EditingTextInputHandle>();
  render(<EditingTextInput ref={ref} {...props} />);
  return {
    handle: ref.current!,
    type: (text: string) => act(() => (host.props as HostProps).onChangeText?.(text)),
    paste: (nativeEvent: object) => (host.props as HostProps).onPaste?.({ nativeEvent }),
  };
}

describe("EditingTextInput on GPUI", () => {
  it("clears the text it has instead of replacing the input", () => {
    const { handle, type } = renderInput({ initialValue: "draft" });
    type("draft!");

    act(() => handle.reset());

    expect(host.writes).toEqual([["", { undoable: false }]]);
    expect(host.mounts).toBe(1);
    expect(handle.getText()).toBe("");
  });

  it("makes a replacement one undo step only when asked to", () => {
    const { handle } = renderInput();

    handle.replaceText("a", { start: 1, end: 1 }, { undoable: true });
    handle.replaceText("b");

    expect(host.writes).toEqual([
      ["a", { selection: { start: 1, end: 1 }, undoable: true }],
      ["b", { selection: undefined, undoable: false }],
    ]);
  });

  it("reports only text that changed", () => {
    const onChangeText = vi.fn();
    const { type } = renderInput({ initialValue: "a", onChangeText });

    type("a");
    type("ab");

    expect(onChangeText.mock.calls).toEqual([["ab"]]);
  });

  it("answers a rich text paste with the caller's text and passes files on", () => {
    const onPasteImages = vi.fn();
    const { paste } = renderInput({
      onPasteImages,
      onPasteText: ({ text, html }) => `${text}|${html}`,
    });
    const file = { uri: "file:///a.png", fileName: "a.png", fileSize: 1, type: "image/png" };

    expect(paste({ files: [], pasteId: 1, text: "a", html: "<b>a</b>" })).toBe("a|<b>a</b>");
    expect(paste({ files: [file] })).toBeUndefined();
    expect(onPasteImages.mock.calls).toEqual([[[file]]]);
  });

  it("leaves pasting to the input when nobody handles pastes", () => {
    renderInput();

    expect((host.props as HostProps).onPaste).toBeUndefined();
  });
});
