#pragma once

#include <boost/regex.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace rngpui::markdown {

/// A JavaScript regular expression, matched over UTF-16 code units as JavaScript
/// does, by a regex engine for bytes.
///
/// An engine for wide characters tests a character against a set by comparing it
/// with each member in turn. The link patterns have sets of dozens of non-ASCII
/// ranges and are searched on every token of a streaming reply, where that took
/// a third of the time to commit it. A pattern can only tell apart a few kinds of
/// non-ASCII characters, though: those in the same of its sets are the same to it.
/// Each kind gets one of the 128 bytes above ASCII, in the pattern and in the text,
/// and the sets become bitmaps.
///
/// Letters outside ASCII keep their case under `caseInsensitive`. Back references,
/// `\p`, `\k` and `\c` are not supported, and neither is the `u` flag.
class JsRegex {
 public:
  static std::optional<JsRegex> compile(
      std::string_view pattern,
      bool caseInsensitive,
      bool dotAll) {
    Pattern parsed;
    if (!parsed.read(units(pattern), dotAll)) {
      return std::nullopt;
    }
    JsRegex regex;
    if (!regex.classify(parsed)) {
      return std::nullopt;
    }
    using namespace boost::regex_constants;
    auto syntax = perl | no_mod_s | no_mod_m;
    if (caseInsensitive) {
      syntax |= icase;
    }
    try {
      regex.regex_ = boost::regex(regex.rewrite(parsed), syntax);
    } catch (...) {
      return std::nullopt;
    }
    return regex;
  }

  /// The matches in `text` that are not empty, in order, as UTF-16 offsets.
  std::vector<std::pair<size_t, size_t>> findAll(std::string_view text) const {
    std::vector<std::pair<size_t, size_t>> found;
    const std::string bytes = encode(text);
    try {
      boost::sregex_iterator it(bytes.begin(), bytes.end(), regex_);
      for (const boost::sregex_iterator end; it != end; ++it) {
        if (it->length() > 0) {
          const auto start = static_cast<size_t>(it->position());
          found.emplace_back(start, start + static_cast<size_t>(it->length()));
        }
      }
    } catch (...) {
      // Too many steps for the engine: what was found so far stands.
    }
    return found;
  }

  bool matches(std::string_view text) const {
    const std::string bytes = encode(text);
    try {
      return boost::regex_search(bytes, regex_);
    } catch (...) {
      return false;
    }
  }

 private:
  using Units = std::vector<uint16_t>;

  /// Code units of UTF-8 text. A byte that starts no character becomes U+FFFD.
  static Units units(std::string_view utf8) {
    Units out;
    out.reserve(utf8.size());
    const auto* bytes = reinterpret_cast<const unsigned char*>(utf8.data());
    const size_t n = utf8.size();
    for (size_t i = 0; i < n;) {
      const unsigned char lead = bytes[i];
      const size_t length = lead < 0x80           ? 1
                            : (lead & 0xE0) == 0xC0 ? 2
                            : (lead & 0xF0) == 0xE0 ? 3
                            : (lead & 0xF8) == 0xF0 ? 4
                                                    : 0;
      uint32_t cp = length == 1 ? lead : lead & (0x7F >> length);
      bool valid = length > 0 && i + length <= n;
      for (size_t k = 1; valid && k < length; k++) {
        valid = (bytes[i + k] & 0xC0) == 0x80;
        cp = (cp << 6) | (bytes[i + k] & 0x3F);
      }
      if (!valid) {
        out.push_back(0xFFFD);
        i += 1;
        continue;
      }
      if (cp > 0xFFFF) {
        out.push_back(static_cast<uint16_t>(0xD800 + ((cp - 0x10000) >> 10)));
        out.push_back(static_cast<uint16_t>(0xDC00 + ((cp - 0x10000) & 0x3FF)));
      } else {
        out.push_back(static_cast<uint16_t>(cp));
      }
      i += length;
    }
    return out;
  }

  struct Range {
    uint16_t from;
    uint16_t to;
    bool holds(uint16_t unit) const {
      return from <= unit && unit <= to;
    }
  };

  /// The non-ASCII members of a set, or a single character.
  struct Set {
    std::vector<Range> ranges;
    bool spaces = false;
    bool others = false;  // Everything but spaces, for `\S`.

    bool holds(uint16_t unit) const {
      return std::any_of(
                 ranges.begin(), ranges.end(), [unit](Range r) { return r.holds(unit); }) ||
             (spaces && isSpace(unit)) || (others && !isSpace(unit));
    }
  };

  static constexpr Range kSpaces[] = {
      {0x00A0, 0x00A0},
      {0x1680, 0x1680},
      {0x2000, 0x200A},
      {0x2028, 0x2029},
      {0x202F, 0x202F},
      {0x205F, 0x205F},
      {0x3000, 0x3000},
      {0xFEFF, 0xFEFF},
  };
  static bool isSpace(uint16_t unit) {
    return std::any_of(std::begin(kSpaces), std::end(kSpaces), [unit](Range r) {
      return r.holds(unit);
    });
  }

  /// The pattern in pieces: text for the engine, and after each text the set
  /// whose bytes follow it.
  struct Pattern {
    struct Piece {
      std::string text;
      std::optional<Set> set;
    };
    std::vector<Piece> pieces{1};

    bool read(const Units& source, bool dotAll) {
      for (size_t i = 0; i < source.size();) {
        const uint16_t unit = source[i];
        if (unit == '[') {
          if (!readSet(source, i)) {
            return false;
          }
        } else if (unit == '\\') {
          const std::optional<Atom> atom = readEscape(source, i);
          if (!atom) {
            return false;
          }
          add(*atom);
        } else if (unit == '.') {
          i++;
          // Line ends in JavaScript, which `.` does not match without the `s` flag.
          pieces.back().text += dotAll ? "[\\s\\S" : "[^\\n\\r";
          if (!dotAll) {
            close(Set{{{0x2028, 0x2029}}});
          }
          pieces.back().text += ']';
        } else if (unit < 0x80) {
          i++;
          pieces.back().text += static_cast<char>(unit);
        } else {
          i++;
          close(Set{{{unit, unit}}});
        }
      }
      return true;
    }

   private:
    struct Atom {
      std::string text;  // For the engine, as it is.
      std::optional<uint16_t> unit;  // Unless it stands for more than one character.
      char space = 0;  // 's' or 'S'.
    };

    /// An ASCII character that means only itself, in a set and outside.
    static Atom literal(uint16_t unit) {
      constexpr char kHex[] = "0123456789ABCDEF";
      Atom atom;
      atom.unit = unit;
      atom.text = {'\\', 'x', kHex[unit >> 4], kHex[unit & 15]};
      return atom;
    }

    /// `\S` for the ASCII characters. The engine's own would take every byte
    /// above them too, also those of the spaces there.
    static constexpr std::string_view kNoSpace = "\\x00-\\x08\\x0E-\\x1F\\x21-\\x7F";

    void close(Set set) {
      pieces.back().set = std::move(set);
      pieces.emplace_back();
    }

    void add(const Atom& atom) {
      if (atom.space) {
        Set set;
        (atom.space == 's' ? set.spaces : set.others) = true;
        pieces.back().text += '[';
        pieces.back().text += atom.space == 's' ? "\\s" : kNoSpace;
        close(std::move(set));
        pieces.back().text += ']';
      } else if (atom.unit && *atom.unit >= 0x80) {
        close(Set{{{*atom.unit, *atom.unit}}});
      } else {
        pieces.back().text += atom.text;
      }
    }

    /// `source[i]` is a backslash. Moves `i` behind the escape.
    static std::optional<Atom> readEscape(const Units& source, size_t& i) {
      if (i + 1 >= source.size()) {
        return std::nullopt;
      }
      const uint16_t kind = source[i + 1];
      if (kind == 'u' || kind == 'x') {
        const size_t digits = kind == 'u' ? 4 : 2;
        uint32_t value = 0;
        if (i + 2 + digits > source.size()) {
          return std::nullopt;
        }
        for (size_t k = 0; k < digits; k++) {
          const uint16_t c = source[i + 2 + k];
          const int digit = c >= '0' && c <= '9'   ? c - '0'
                            : c >= 'a' && c <= 'f' ? c - 'a' + 10
                            : c >= 'A' && c <= 'F' ? c - 'A' + 10
                                                   : -1;
          if (digit < 0) {
            return std::nullopt;
          }
          value = value * 16 + static_cast<uint32_t>(digit);
        }
        i += 2 + digits;
        if (value < 0x80) {
          return literal(static_cast<uint16_t>(value));
        }
        Atom atom;
        atom.unit = static_cast<uint16_t>(value);
        return atom;
      }
      if (kind >= 0x80 || (kind >= '1' && kind <= '9') || kind == 'p' || kind == 'P' ||
          kind == 'k' || kind == 'c') {
        return std::nullopt;
      }
      i += 2;
      if (kind == '0') {
        return literal(0);
      }
      constexpr std::string_view kClasses = "dDwWbB";
      constexpr std::string_view kControls = "nrtfv";
      Atom atom;
      if (kind == 's' || kind == 'S') {
        atom.space = static_cast<char>(kind);
      } else if (kClasses.find(static_cast<char>(kind)) != std::string_view::npos) {
        atom.text = {'\\', static_cast<char>(kind)};
      } else if (kControls.find(static_cast<char>(kind)) != std::string_view::npos) {
        atom.text = {'\\', static_cast<char>(kind)};
        atom.unit = kind;
      } else {
        // The character itself, where `\<` or `\'` would be an anchor for the engine.
        return literal(kind);
      }
      return atom;
    }

    /// `source[i]` opens a set. Moves `i` behind its end.
    bool readSet(const Units& source, size_t& i) {
      Set set;
      std::string& text = pieces.back().text;
      text += '[';
      i++;
      if (i < source.size() && source[i] == '^') {
        text += '^';
        i++;
      }
      const auto next = [&]() -> std::optional<Atom> {
        if (source[i] == '\\') {
          return readEscape(source, i);
        }
        const uint16_t unit = source[i++];
        if (unit < 0x80) {
          return literal(unit);
        }
        Atom atom;
        atom.unit = unit;
        return atom;
      };
      while (i < source.size() && source[i] != ']') {
        const std::optional<Atom> from = next();
        if (!from) {
          return false;
        }
        if (from->space) {
          (from->space == 's' ? set.spaces : set.others) = true;
          text += from->space == 's' ? "\\s" : kNoSpace;
          continue;
        }
        const bool isRange =
            i + 1 < source.size() && source[i] == '-' && source[i + 1] != ']' && from->unit;
        if (!isRange) {
          if (from->unit && *from->unit >= 0x80) {
            set.ranges.push_back({*from->unit, *from->unit});
          } else {
            text += from->text;
          }
          continue;
        }
        i++;
        const std::optional<Atom> to = next();
        if (!to || !to->unit) {
          return false;
        }
        const bool fromAscii = *from->unit < 0x80;
        const bool toAscii = *to->unit < 0x80;
        if (fromAscii) {
          text += from->text + '-' + (toAscii ? to->text : "\\x7F");
        }
        if (!toAscii) {
          set.ranges.push_back({fromAscii ? uint16_t{0x80} : *from->unit, *to->unit});
        } else if (!fromAscii) {
          return false;
        }
      }
      if (i >= source.size()) {
        return false;
      }
      i++;
      close(std::move(set));
      pieces.back().text += ']';
      return true;
    }
  };

  /// Cuts the characters from U+0080 on where a set begins or ends, and gives the
  /// parts that are in the same sets the same byte.
  bool classify(const Pattern& pattern) {
    std::vector<uint32_t> cuts{0x80};
    const auto cut = [&cuts](Range r) {
      cuts.push_back(r.from);
      cuts.push_back(uint32_t{r.to} + 1);
    };
    bool spaces = false;
    for (const auto& piece : pattern.pieces) {
      if (piece.set) {
        std::for_each(piece.set->ranges.begin(), piece.set->ranges.end(), cut);
        spaces |= piece.set->spaces || piece.set->others;
      }
    }
    if (spaces) {
      std::for_each(std::begin(kSpaces), std::end(kSpaces), cut);
    }
    std::sort(cuts.begin(), cuts.end());
    cuts.erase(std::unique(cuts.begin(), cuts.end()), cuts.end());

    std::vector<std::vector<bool>> kinds;
    for (const uint32_t start : cuts) {
      if (start > 0xFFFF) {
        break;
      }
      std::vector<bool> kind;
      for (const auto& piece : pattern.pieces) {
        kind.push_back(piece.set && piece.set->holds(static_cast<uint16_t>(start)));
      }
      const auto known = std::find(kinds.begin(), kinds.end(), kind);
      const auto index = static_cast<size_t>(known - kinds.begin());
      if (index >= 0x80) {
        return false;
      }
      if (known == kinds.end()) {
        kinds.push_back(std::move(kind));
      }
      starts_.push_back(static_cast<uint16_t>(start));
      bytes_.push_back(static_cast<char>(0x80 + index));
    }
    return true;
  }

  std::string rewrite(const Pattern& pattern) const {
    std::string out;
    for (const auto& piece : pattern.pieces) {
      out += piece.text;
      if (piece.set) {
        std::string members;
        for (size_t i = 0; i < starts_.size(); i++) {
          if (piece.set->holds(starts_[i]) && members.find(bytes_[i]) == std::string::npos) {
            members += bytes_[i];
          }
        }
        out += members;
      }
    }
    return out;
  }

  /// One byte for each code unit, so an offset in it is an offset in JavaScript.
  std::string encode(std::string_view text) const {
    std::string out;
    out.reserve(text.size());
    if (std::all_of(text.begin(), text.end(), [](char c) {
          return static_cast<unsigned char>(c) < 0x80;
        })) {
      out.assign(text);
      return out;
    }
    for (const uint16_t unit : units(text)) {
      if (unit < 0x80) {
        out += static_cast<char>(unit);
      } else {
        const auto after = std::upper_bound(starts_.begin(), starts_.end(), unit);
        out += bytes_[static_cast<size_t>(after - starts_.begin()) - 1];
      }
    }
    return out;
  }

  boost::regex regex_;
  // Where each part of the characters from U+0080 on starts, and its byte.
  std::vector<uint16_t> starts_;
  std::string bytes_;
};

} // namespace rngpui::markdown
