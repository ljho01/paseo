import Desktop from "../desktop/src/NativePaseoDesktop";

/** The app's locale, then the languages of the system settings, as `navigator.languages` has them. */
export function getLocales() {
  return Desktop.languages().map((languageTag) => ({
    languageTag,
    languageCode: languageTag.split("-")[0],
  }));
}
