module.exports = {
  dependency: {
    platforms: {
      desktop: {
        crate: "rn-gpui-browser",
        hostComponents: [{ name: "PaseoBrowserPageView", nativeSurface: true }],
      },
    },
  },
};
