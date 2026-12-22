// The AppKit half of what internal.h and window.h declare for the platform.

#import <Cocoa/Cocoa.h>

#include <algorithm>
#include <string>

#include "baa/internal.h"
#include "baa/window.h"
#include "base/functional/bind.h"
#include "base/strings/sys_string_conversions.h"
#import "chrome/browser/chrome_browser_application_mac.h"
#include "chrome/browser/shell_integration.h"
#include "components/input/native_web_keyboard_event.h"
#include "content/public/browser/web_contents.h"
#include "ui/base/l10n/l10n_util_mac.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/mac/coordinate_conversion.h"

namespace baa {

void* HostViewOf(content::WebContents* contents) {
  return (__bridge void*)contents->GetNativeView().GetNativeNSView();
}

void FocusPage(content::WebContents* contents) {
  contents->Focus();
}

void* OsEventOf(const input::NativeWebKeyboardEvent& event) {
  return (__bridge void*)event.os_event.Get();
}

std::string MenuLabel(const std::u16string& label) {
  return base::SysNSStringToUTF8(l10n_util::FixUpWindowsStyleLabel(label));
}

void CancelQuit() {
  chrome_browser_application_mac::CancelTerminate();
}

void AskToBeDefaultBrowser() {
  shell_integration::SetAsDefaultBrowser();
}

gfx::NativeWindow WindowOf(gfx::NativeView view) {
  return gfx::NativeWindow(view.GetNativeNSView().window);
}

gfx::Rect WindowBoundsOf(gfx::NativeView view) {
  NSWindow* window = view.GetNativeNSView().window;
  return window ? gfx::ScreenRectFromNSRect(window.frame) : gfx::Rect();
}

bool WindowIsKey(gfx::NativeView view) {
  return view.GetNativeNSView().window.keyWindow;
}

// The views dialogs of M2 (HTTP auth, install prompts) become top-level
// windows that are not children of ours, so the position is in screen
// coordinates: centred at the top of the page.
gfx::Point DialogPositionOver(gfx::NativeView native_view, const gfx::Size& size) {
  NSView* view = native_view.GetNativeNSView();
  if (!view || !view.window) {
    return gfx::Point();
  }
  NSRect in_window = [view convertRect:view.bounds toView:nil];
  gfx::Rect screen = gfx::ScreenRectFromNSRect([view.window convertRectToScreen:in_window]);
  return gfx::Point(screen.x() + std::max(0, (screen.width() - size.width()) / 2), screen.y());
}

gfx::Size MaximumDialogSizeIn(gfx::NativeView native_view) {
  NSView* view = native_view.GetNativeNSView();
  return view ? gfx::Size(view.bounds.size.width, view.bounds.size.height) : gfx::Size();
}

base::ScopedClosureRunner WatchPlaceOf(gfx::NativeView native_view, base::RepeatingClosure moved) {
  NSView* view = native_view.GetNativeNSView();
  view.postsFrameChangedNotifications = YES;
  id frame_watch = [NSNotificationCenter.defaultCenter
      addObserverForName:NSViewFrameDidChangeNotification
                  object:view
                   queue:nil
              usingBlock:^(NSNotification*) {
                moved.Run();
              }];
  // A dialog shown while our window was on another Space is no child window
  // (dialog-child-window.patch), so it does not move with ours by itself.
  id window_watch = [NSNotificationCenter.defaultCenter
      addObserverForName:NSWindowDidMoveNotification
                  object:nil
                   queue:nil
              usingBlock:^(NSNotification* note) {
                if (note.object == native_view.GetNativeNSView().window) {
                  moved.Run();
                }
              }];
  return base::ScopedClosureRunner(base::BindOnce(^{
    [NSNotificationCenter.defaultCenter removeObserver:frame_watch];
    [NSNotificationCenter.defaultCenter removeObserver:window_watch];
  }));
}

}  // namespace baa
