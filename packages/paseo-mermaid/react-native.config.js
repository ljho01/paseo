module.exports = {
  dependency: {
    platforms: {
      desktop: {
        cmake: "desktop",
        crate: "rn-gpui-mermaid",
        hostComponents: [{ name: "PaseoMermaidView" }],
      },
    },
  },
};
