// The app's JavaScript engine, running a script of our own on the calling
// thread. Rust owns that thread and calls what is extern "C" here; every call
// on one runtime has to come from the thread that made it.
#include "GpuiJsEngine.h"

#include <cxxreact/MessageQueueThread.h>
#include <jsi/jsi.h>
#include <react/runtime/JSRuntimeFactory.h>

#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <exception>
#include <functional>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <utility>

namespace jsi = facebook::jsi;

extern "C" {

// Takes the numbers a host function answers with.
using PaseoMermaidNumbers = void (*)(void* sink, const double* values, size_t count);

struct PaseoMermaidStyledText {
  const char* text;
  size_t textLength;
  const char* families;
  size_t familiesLength;
  double size;
  double weight;
  bool italic;
};

struct PaseoMermaidHost {
  void (*measureText)(
      const PaseoMermaidStyledText* text,
      void* sink,
      PaseoMermaidNumbers answer);
  void (*inkBetween)(
      const PaseoMermaidStyledText* text,
      double top,
      double bottom,
      void* sink,
      PaseoMermaidNumbers answer);
  void (*lineBreaks)(
      const char* text,
      size_t textLength,
      void* sink,
      PaseoMermaidNumbers answer);
};

struct PaseoMermaidText {
  char* data;
  size_t length;
  bool failed;
};

} // extern "C"

namespace {

// The calling thread as the queue that the engine expects. What the engine
// posts from its own threads waits for the next call into the runtime.
class CallingThread final : public facebook::react::MessageQueueThread {
 public:
  void runOnQueue(std::function<void()>&& work) override {
    std::lock_guard lock(mutex_);
    posted_.push_back(std::move(work));
  }

  void runOnQueueSync(std::function<void()>&& work) override {
    work();
  }

  void quitSynchronous() override {}

  void runPosted() {
    std::deque<std::function<void()>> work;
    {
      std::lock_guard lock(mutex_);
      work.swap(posted_);
    }
    for (auto& task : work) {
      task();
    }
  }

 private:
  std::mutex mutex_;
  std::deque<std::function<void()>> posted_;
};

// The script is part of the executable, so it is neither copied nor freed.
class StaticScript final : public jsi::Buffer {
 public:
  StaticScript(const uint8_t* data, size_t size) : data_(data), size_(size) {}
  size_t size() const override {
    return size_;
  }
  const uint8_t* data() const override {
    return data_;
  }

 private:
  const uint8_t* data_;
  size_t size_;
};

struct NumberArray {
  jsi::Runtime& runtime;
  jsi::Value value;

  static void answer(void* sink, const double* values, size_t count) {
    auto& self = *static_cast<NumberArray*>(sink);
    jsi::Array array(self.runtime, count);
    for (size_t i = 0; i < count; i++) {
      array.setValueAtIndex(self.runtime, i, values[i]);
    }
    self.value = std::move(array);
  }
};

// The five arguments that a text and its font are, for the length of a call.
struct StyledArguments {
  std::string text;
  std::string families;
  PaseoMermaidStyledText value;

  StyledArguments(jsi::Runtime& rt, const jsi::Value* args, size_t count) {
    if (count < 5) {
      throw jsi::JSError(rt, "A text and its font take five arguments");
    }
    text = args[0].getString(rt).utf8(rt);
    families = args[1].getString(rt).utf8(rt);
    value = {
        text.data(),
        text.size(),
        families.data(),
        families.size(),
        args[2].asNumber(),
        args[3].asNumber(),
        args[4].getBool()};
  }
  StyledArguments(const StyledArguments&) = delete;
  StyledArguments& operator=(const StyledArguments&) = delete;
};

PaseoMermaidText copied(const std::string& text, bool failed) {
  auto* data = static_cast<char*>(std::malloc(text.size() + 1));
  std::memcpy(data, text.c_str(), text.size() + 1);
  return {data, text.size(), failed};
}

} // namespace

struct PaseoMermaidRuntime {
  std::shared_ptr<CallingThread> thread = std::make_shared<CallingThread>();
  std::unique_ptr<facebook::react::JSRuntime> engine;
  std::string posted;
  bool hasPosted = false;

  void install(const PaseoMermaidHost& host) {
    auto& runtime = engine->getRuntime();
    auto function = [&runtime](const char* name, unsigned count, jsi::HostFunctionType body) {
      runtime.global().setProperty(
          runtime,
          name,
          jsi::Function::createFromHostFunction(
              runtime, jsi::PropNameID::forAscii(runtime, name), count, std::move(body)));
    };
    function(
        "hostMeasureText",
        5,
        [host](jsi::Runtime& rt, const jsi::Value&, const jsi::Value* args, size_t count) {
          StyledArguments text(rt, args, count);
          NumberArray numbers{rt, {}};
          host.measureText(&text.value, &numbers, NumberArray::answer);
          return std::move(numbers.value);
        });
    function(
        "hostInkBetween",
        7,
        [host](jsi::Runtime& rt, const jsi::Value&, const jsi::Value* args, size_t count) {
          StyledArguments text(rt, args, count);
          double top = count > 6 ? args[5].asNumber() : 0;
          double bottom = count > 6 ? args[6].asNumber() : 0;
          NumberArray numbers{rt, {}};
          host.inkBetween(&text.value, top, bottom, &numbers, NumberArray::answer);
          return std::move(numbers.value);
        });
    function(
        "hostLineBreaks",
        1,
        [host](jsi::Runtime& rt, const jsi::Value&, const jsi::Value* args, size_t count) {
          auto text = count > 0 ? args[0].getString(rt).utf8(rt) : std::string();
          NumberArray numbers{rt, {}};
          host.lineBreaks(text.data(), text.size(), &numbers, NumberArray::answer);
          return std::move(numbers.value);
        });
    function(
        "hostPost",
        1,
        [this](jsi::Runtime& rt, const jsi::Value&, const jsi::Value* args, size_t count) {
          posted = count > 0 ? args[0].getString(rt).utf8(rt) : std::string();
          hasPosted = true;
          return jsi::Value();
        });
  }

  // Calls a global function with a string, and runs timers and promises until
  // the script posts its answer.
  std::string call(const char* name, const std::string& argument) {
    auto& runtime = engine->getRuntime();
    hasPosted = false;
    thread->runPosted();
    runtime.global()
        .getPropertyAsFunction(runtime, name)
        .call(runtime, jsi::String::createFromUtf8(runtime, argument));
    auto advance = runtime.global().getPropertyAsFunction(runtime, "advanceTimers");
    while (true) {
      runtime.drainMicrotasks();
      thread->runPosted();
      if (hasPosted) {
        return std::move(posted);
      }
      if (!advance.call(runtime).getBool()) {
        runtime.drainMicrotasks();
        if (hasPosted) {
          return std::move(posted);
        }
        throw std::runtime_error("The script stopped without an answer");
      }
    }
  }
};

extern "C" {

// Null when the script fails, with the reason in `error`.
PaseoMermaidRuntime* paseo_mermaid_runtime_new(
    const uint8_t* script,
    size_t length,
    const PaseoMermaidHost* host,
    PaseoMermaidText* error) {
  try {
    auto runtime = std::make_unique<PaseoMermaidRuntime>();
    runtime->engine =
        rngpui::activeJsEngine().makeRuntimeFactory()->createJSRuntime(runtime->thread);
    runtime->install(*host);
    runtime->engine->getRuntime().evaluateJavaScript(
        std::make_shared<StaticScript>(script, length), "paseo-mermaid.js");
    return runtime.release();
  } catch (const std::exception& problem) {
    *error = copied(problem.what(), true);
  } catch (...) {
    *error = copied("The engine failed", true);
  }
  return nullptr;
}

PaseoMermaidText paseo_mermaid_runtime_call(
    PaseoMermaidRuntime* runtime,
    const char* name,
    const char* argument,
    size_t length) {
  try {
    return copied(runtime->call(name, std::string(argument, length)), false);
  } catch (const std::exception& problem) {
    return copied(problem.what(), true);
  } catch (...) {
    return copied("The engine failed", true);
  }
}

void paseo_mermaid_runtime_delete(PaseoMermaidRuntime* runtime) {
  delete runtime;
}

void paseo_mermaid_text_free(PaseoMermaidText text) {
  std::free(text.data);
}

} // extern "C"
