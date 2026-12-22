// NSApp and the run loop. See PLAN-chromium-phase2.md (run ownership).

#import <Cocoa/Cocoa.h>

#include <vector>

#include "baa/internal.h"
#include "base/command_line.h"
#import "chrome/browser/chrome_browser_application_mac.h"

extern "C" int ChromeMain(int argc, const char** argv);

// On macOS Chromium's message pump runs tasks only while RunLoop::Run is on
// the stack, so Chromium owns [NSApp run]: the UI's call becomes ChromeMain,
// whose RunLoop calls [NSApp run] again and gets the real loop.
//
// gpui keeps its platform pointer in an NSApp ivar named `platform`
// (gpui_macos's GPUIApplication) and fetches NSApp through +sharedApplication,
// which hands back this instance.
@interface BaaApplication : BrowserCrApplication {
  void* platform;
}
@end

@implementation BaaApplication {
  BOOL _chromiumStarted;
}

- (void)run {
  if (_chromiumStarted) {
    [super run];
    return;
  }
  _chromiumStarted = YES;
  baa::RunChrome();
}

@end

namespace baa {

void InstallPlatformApp(const std::vector<const char*>& argv) {
  // +[BrowserCrApplication initialize] reads the command line; content's own
  // Init later is a no-op.
  base::CommandLine::Init(static_cast<int>(argv.size()), argv.data());
  [BaaApplication sharedApplication];
}

int ChromeMainWith(std::vector<const char*>& argv) {
  return ChromeMain(static_cast<int>(argv.size()), argv.data());
}

}  // namespace baa
