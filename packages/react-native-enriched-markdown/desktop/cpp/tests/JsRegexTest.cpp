// Prints the matches of patterns in texts, for JsRegex.test.mjs to compare with JavaScript's.
//
// Input: records of `<flags> <pattern bytes> <text bytes>\n<pattern><text>`.
// Output: one line for each record, `!` for a pattern that does not compile, else
// `<whether it matches at all>` and the matches as `<start>,<end>`.

#include "../JsRegex.h"

#include <iostream>
#include <map>

int main() {
  std::ios::sync_with_stdio(false);
  std::map<std::string, std::optional<rngpui::markdown::JsRegex>> compiled;
  std::string flags;
  size_t patternSize = 0;
  size_t textSize = 0;
  while (std::cin >> flags >> patternSize >> textSize) {
    std::cin.get();
    std::string pattern(patternSize, '\0');
    std::string text(textSize, '\0');
    std::cin.read(pattern.data(), static_cast<std::streamsize>(patternSize));
    std::cin.read(text.data(), static_cast<std::streamsize>(textSize));
    auto known = compiled.find(flags + pattern);
    if (known == compiled.end()) {
      known = compiled
                  .emplace(
                      flags + pattern,
                      rngpui::markdown::JsRegex::compile(
                          pattern,
                          flags.find('i') != std::string::npos,
                          flags.find('s') != std::string::npos))
                  .first;
    }
    if (!known->second) {
      std::cout << "!\n";
      continue;
    }
    std::cout << (known->second->matches(text) ? 1 : 0);
    for (const auto& [start, end] : known->second->findAll(text)) {
      std::cout << ' ' << start << ',' << end;
    }
    std::cout << '\n';
  }
}
