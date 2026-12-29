import { Linking } from "react-native";

/**
 * Keeps `paseo:` links from the libraries. The router behind them takes any such link for the
 * address of a page, and shows an error for one it does not know. `src/gpui-desktop` opens the
 * ones that name a place in the app.
 */
const getInitialURL = Linking.getInitialURL.bind(Linking);
const addEventListener = Linking.addEventListener.bind(Linking);

const isPaseoLink = (url) => /^paseo:/i.test(url);

Linking.getInitialURL = async () => {
  const url = await getInitialURL();
  return url && !isPaseoLink(url) ? url : null;
};
Linking.addEventListener = (type, listener) =>
  addEventListener(type, (event) => {
    if (!isPaseoLink(event.url)) listener(event);
  });

/** The link that started the app, whatever it is. */
export const getLaunchUrl = getInitialURL;

export function onUrl(listener) {
  return addEventListener("url", ({ url }) => listener(url));
}
