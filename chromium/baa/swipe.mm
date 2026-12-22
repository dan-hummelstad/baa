// History swipes: Chrome's two-finger swipe handed to the app
// (patches/baa/history-swipe-hook.patch), and a picture of each page a tab
// leaves so the app can show the page a swipe goes to.

#import <Cocoa/Cocoa.h>

#include <cstdint>
#include <list>
#include <utility>
#include <vector>

#include "baa/baa.h"
#include "baa/internal.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "chrome/browser/renderer_host/baa_history_swipe_hook.h"
#include "chrome/browser/ui/browser_commands.h"
#include "components/viz/common/frame_sinks/copy_output_result.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "third_party/skia/include/core/SkImageInfo.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"

namespace baa {

namespace {

struct Picture {
  uintptr_t contents;  // identity only, never dereferenced
  int entry;           // NavigationEntry::GetUniqueID
  SkBitmap bitmap;
};

// ponytail: the 12 newest pictures over all tabs, at the screen's own pixels
// so that a page and its picture look alike (about 20 MB each on a laptop, 60 MB
// on a 5K display). Ceiling: a page further back swipes in as a blank sheet.
// Upgrade: Chrome's own NavigationEntryScreenshotCache, which compresses
// (Android-only plumbing today).
constexpr size_t kMaxPictures = 12;

std::list<Picture>& Pictures() {
  static base::NoDestructor<std::list<Picture>> pictures;
  return *pictures;
}

uintptr_t Key(content::WebContents* contents) {
  return reinterpret_cast<uintptr_t>(contents);
}

void Keep(base::WeakPtr<content::WebContents> contents,
          int entry,
          const content::CopyFromSurfaceResult& result) {
  if (!contents || !result.has_value() || result->bitmap.drawsNothing()) {
    return;
  }
  uintptr_t key = Key(contents.get());
  auto& pictures = Pictures();
  pictures.remove_if([&](const Picture& p) { return p.contents == key && p.entry == entry; });
  pictures.push_front({key, entry, result->bitmap});
  if (pictures.size() > kMaxPictures) {
    pictures.pop_back();
  }
}

struct Pixels {
  std::vector<uint8_t> bgra;
  int width = 0, height = 0;
};

// The picture of `entry`, empty if there is none.
Pixels PixelsOf(content::WebContents* contents, int entry) {
  Pixels out;
  for (const Picture& p : Pictures()) {
    if (p.contents != Key(contents) || p.entry != entry) {
      continue;
    }
    // Whatever Skia gave us, the app reads BGRA premultiplied.
    SkImageInfo info = SkImageInfo::Make(p.bitmap.width(), p.bitmap.height(),
                                         kBGRA_8888_SkColorType, kPremul_SkAlphaType);
    out.bgra.resize(info.computeMinByteSize());
    if (p.bitmap.readPixels(info, out.bgra.data(), info.minRowBytes(), 0, 0)) {
      out.width = info.width();
      out.height = info.height();
    } else {
      out.bgra.clear();
    }
    break;
  }
  return out;
}

// How far across a swipe is when the tab goes, so that the page is there by
// the time the swipe ends.
constexpr double kGoAt = 0.18;

// The swipe under way; there is one trackpad. By tab id: once the tab has
// gone, the view the swipe began on may be freed.
struct Swipe {
  uint64_t tab = 0;
  int from = 0;  // NavigationEntry::GetUniqueID of the page it began on
  bool went = false;
};
Swipe g_swipe;

void Go(content::WebContents* contents, bool forward) {
  if (forward) {
    chrome::GoForward(contents);
  } else {
    chrome::GoBack(contents);
  }
}

// A swipe that went and was let go back: the tab returns to where it began.
void Return(content::WebContents* contents, int from) {
  content::NavigationController& controller = contents->GetController();
  content::NavigationEntry* now = controller.GetLastCommittedEntry();
  if (now && now->GetUniqueID() == from) {
    contents->Stop();  // still on its way
    return;
  }
  // By id: the page it went to may have changed the list. Gone if it added an entry.
  for (int i = 0; i < controller.GetEntryCount(); ++i) {
    if (controller.GetEntryAtIndex(i)->GetUniqueID() == from) {
      controller.GoToIndex(i);
      return;
    }
  }
}

void OnSwipe(void* view, int phase, bool forward, double amount) {
  if (phase == BAA_SWIPE_BEGAN) {
    g_swipe = {.tab = IdOf(TabForWidgetView(gfx::NativeView((__bridge NSView*)view)))};
  }
  BaaTab* tab = TabFromId(g_swipe.tab);
  content::WebContents* contents = ContentsOf(tab);
  if (!contents || !TabAnnounced(tab)) {
    return;
  }
  auto send = [&](int phase, const Pixels& p) {
    Callbacks().swipe(CallbackContext(), g_swipe.tab, phase, forward, static_cast<float>(amount),
                      p.bgra.empty() ? nullptr : p.bgra.data(), p.width, p.height);
  };
  content::NavigationController& controller = contents->GetController();
  const int offset = forward ? 1 : -1;
  if (phase == BAA_SWIPE_BEGAN) {
    if (auto* entry = controller.GetLastCommittedEntry()) {
      g_swipe.from = entry->GetUniqueID();
      // The page as the swipe leaves it. An older picture must not pass for it below.
      Pictures().remove_if([&](const Picture& p) {
        return p.contents == Key(contents) && p.entry == g_swipe.from;
      });
      KeepPicture(contents);
    }
    auto* to = controller.GetEntryAtOffset(offset);
    send(phase, to ? PixelsOf(contents, to->GetUniqueID()) : Pixels());
    return;
  }
  // Not for a page that may ask before it is left, nor for a swipe back to the
  // opener, which closes the tab: neither can be taken back.
  if (phase == BAA_SWIPE_CHANGED && !g_swipe.went && amount >= kGoAt &&
      controller.CanGoToOffset(offset) && !contents->NeedToFireBeforeUnload()) {
    if (Pixels leaving = PixelsOf(contents, g_swipe.from); !leaving.bgra.empty()) {
      g_swipe.went = true;
      send(BAA_SWIPE_WENT, leaving);
      Go(contents, forward);
      return;
    }
  }
  send(phase, Pixels());
  if (phase == BAA_SWIPE_CHANGED) {
    return;
  }
  Swipe ended = std::exchange(g_swipe, {});
  if (phase == BAA_SWIPE_DONE && !ended.went) {
    Go(contents, forward);
  } else if (phase == BAA_SWIPE_CANCELLED && ended.went) {
    Return(contents, ended.from);
  }
}

bool g_sheet = true;

}  // namespace

void KeepPicture(content::WebContents* contents) {
  content::NavigationEntry* entry = contents->GetController().GetLastCommittedEntry();
  content::RenderWidgetHostView* view = contents->GetRenderWidgetHostView();
  if (!entry || !view || !view->IsSurfaceAvailableForCopy()) {
    return;
  }
  // The page as it was left; a hidden tab's last frame is fine too.
  view->CopyFromSurface(gfx::Rect(), gfx::Size(), base::Seconds(1),
                        base::BindOnce(&Keep, contents->GetWeakPtr(), entry->GetUniqueID()));
}

void ForgetPictures(content::WebContents* contents) {
  uintptr_t key = Key(contents);
  Pictures().remove_if([&](const Picture& p) { return p.contents == key; });
}

void InstallSwipeHook() {
  g_baa_history_swipe = g_sheet ? &OnSwipe : nullptr;
}

}  // namespace baa

void baa_set_swipe_sheet(bool on) {
  baa::g_sheet = on;
  baa::InstallSwipeHook();
}
