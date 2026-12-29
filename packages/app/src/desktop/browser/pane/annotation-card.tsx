import { useCallback, useRef, useState } from "react";
import { Pressable, Text, View } from "react-native";
import X from "lucide-react-native/icons/x";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { FormTextInput } from "@/components/ui/form-field";
import type { Theme } from "@/styles/theme";
import { truncateText, type BrowserElementAnnotation } from "./element-attachment";
import type { BrowserElementSelection } from "./element-selector";

const ThemedCloseIcon = withUnistyles(X);
const mutedIconMapping = (theme: Theme) => ({ color: theme.colors.foregroundMuted });

interface AnnotationDraft {
  comment: string;
  setComment: (comment: string) => void;
  submit: () => void;
}

/** The comment being typed, apart from the card so that its host can submit it from a shortcut. */
export function useAnnotationDraft(
  onSubmit: (annotation: BrowserElementAnnotation) => void,
): AnnotationDraft {
  const [comment, setComment] = useState("");
  const commentRef = useRef(comment);
  commentRef.current = comment;
  const submit = useCallback(() => {
    onSubmit({ comment: commentRef.current });
  }, [onSubmit]);
  return { comment, setComment, submit };
}

export function AnnotationCard({
  selection,
  draft,
  onCancel,
}: {
  selection: BrowserElementSelection;
  draft: AnnotationDraft;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const elementText = truncateText(selection.text.trim().replace(/\s+/g, " "), 60);
  const elementLabel = elementText ? `${selection.tag} · ${elementText}` : selection.tag;

  return (
    <View style={styles.card}>
      <View style={styles.header}>
        <Text numberOfLines={1} style={styles.title}>
          {t("workspace.browser.annotate.title")}
        </Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t("workspace.browser.annotate.cancel")}
          onPress={onCancel}
          style={styles.closeButton}
        >
          <ThemedCloseIcon size={16} uniProps={mutedIconMapping} />
        </Pressable>
      </View>
      <Text numberOfLines={1} style={styles.element}>
        {elementLabel}
      </Text>
      <FormTextInput
        accessibilityLabel={t("workspace.browser.annotate.placeholder")}
        autoFocus
        multiline
        numberOfLines={3}
        onChangeText={draft.setComment}
        placeholder={t("workspace.browser.annotate.placeholder")}
        initialValue={draft.comment}
      />
      <View style={styles.actions}>
        <Button variant="ghost" onPress={onCancel}>
          {t("workspace.browser.annotate.cancel")}
        </Button>
        <Button variant="default" onPress={draft.submit}>
          {t("workspace.browser.annotate.submit")}
        </Button>
      </View>
    </View>
  );
}

const styles = StyleSheet.create((theme) => ({
  card: {
    width: "100%",
    maxWidth: 420,
    gap: theme.spacing[2],
    padding: theme.spacing[3],
    borderRadius: theme.borderRadius.lg,
    borderWidth: 1,
    borderColor: theme.colors.border,
    backgroundColor: theme.colors.surface0,
    shadowColor: "#000",
    shadowOpacity: 0.18,
    shadowRadius: 16,
    shadowOffset: { width: 0, height: 6 },
  },
  header: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    gap: theme.spacing[2],
  },
  title: {
    flex: 1,
    fontSize: theme.fontSize.base,
    fontWeight: "600",
    color: theme.colors.foreground,
  },
  closeButton: {
    width: 24,
    height: 24,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: theme.borderRadius.md,
  },
  element: {
    fontSize: theme.fontSize.sm,
    color: theme.colors.foregroundMuted,
    marginBottom: theme.spacing[2],
  },
  actions: {
    flexDirection: "row",
    justifyContent: "flex-end",
    gap: theme.spacing[2],
  },
}));
