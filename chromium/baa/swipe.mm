// History swipes: Chrome's two-finger swipe handed to the app
// (patches/baa/history-swipe-hook.patch), and a picture of each page a tab
// leaves so the app can show the page a swipe goes to.

#import <Cocoa/Cocoa.h>

#include <cstdint>
#include <list>
#include <vector>

#include "baa/baa.h"
#include "baa/internal.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "chrome/browser/renderer_host/baa_history_swipe_hook.h"
#include "components/viz/common/frame_sinks/copy_output_result.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "third_party/skia/include/core/SkImageInfo.h"
#include "ui/gfx/geometry/rect.h"

namespace baa {

namespace {

struct Picture {
  uintptr_t contents;  // identity only, never dereferenced
  int entry;           // NavigationEntry::GetUniqueID
  SkBitmap bitmap;
};

// ponytail: the 12 newest pictures over all tabs, at the page's size in points
// (about 8 MB each on a large display). Ceiling: a page further back swipes in
// as a blank sheet. Upgrade: Chrome's own NavigationEntryScreenshotCache, which
// compresses (Android-only plumbing today).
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

// The picture of `entry`, as the app reads it: BGRA premultiplied. Empty if there is none.
std::vector<uint8_t> PictureOf(content::WebContents* contents,
                               content::NavigationEntry* entry,
                               int* width,
                               int* height) {
  std::vector<uint8_t> pixels;
  if (!entry) {
    return pixels;
  }
  for (const Picture& p : Pictures()) {
    if (p.contents != Key(contents) || p.entry != entry->GetUniqueID()) {
      continue;
    }
    SkImageInfo info = SkImageInfo::Make(p.bitmap.width(), p.bitmap.height(),
                                         kBGRA_8888_SkColorType, kPremul_SkAlphaType);
    pixels.resize(info.computeMinByteSize());
    if (p.bitmap.readPixels(info, pixels.data(), info.minRowBytes(), 0, 0)) {
      *width = info.width();
      *height = info.height();
    } else {
      pixels.clear();
    }
    break;
  }
  return pixels;
}

// The tab of the swipe under way. Once the fingers lift the tab navigates, and
// a page from the back/forward cache brings its own view, so the view the swipe
// began over no longer finds the tab.
uint64_t g_swiping = 0;
// The fingers lifted and the navigation has not committed yet.
bool g_released = false;

void OnSwipe(void* view, int phase, bool forward, double amount) {
  BaaTab* tab = phase == BAA_SWIPE_BEGAN ? TabForWidgetView(view) : TabFromId(g_swiping);
  content::WebContents* contents = ContentsOf(tab);
  if (!contents || !TabAnnounced(tab)) {
    return;
  }
  std::vector<uint8_t> pixels;
  int width = 0, height = 0;
  auto& controller = contents->GetController();
  if (phase == BAA_SWIPE_BEGAN) {
    g_swiping = IdOf(tab);
    g_released = false;
    // The page as the swipe leaves it, for RELEASED and for a swipe back to it.
    // The copy made when the navigation starts often fails: a back/forward
    // cache restore swaps the page out first.
    KeepPicture(contents);
    pixels = PictureOf(contents, controller.GetEntryAtOffset(forward ? 1 : -1), &width, &height);
  } else if (phase == BAA_SWIPE_RELEASED) {
    g_released = true;
    // Called before the navigation: the last committed entry is the page leaving.
    pixels = PictureOf(contents, controller.GetLastCommittedEntry(), &width, &height);
  }
  Callbacks().swipe(CallbackContext(), IdOf(tab), phase, forward, static_cast<float>(amount),
                    pixels.empty() ? nullptr : pixels.data(), width, height);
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
  view->CopyFromSurface(gfx::Rect(), view->GetViewBounds().size(), base::Seconds(1),
                        base::BindOnce(&Keep, contents->GetWeakPtr(), entry->GetUniqueID()));
}

void SwipeCommitted(content::WebContents* contents) {
  BaaTab* tab = TabFor(contents);
  if (!g_released || !tab || IdOf(tab) != g_swiping || !TabAnnounced(tab)) {
    return;
  }
  g_released = false;
  Callbacks().swipe(CallbackContext(), g_swiping, BAA_SWIPE_LANDED, false, 1.0f, nullptr, 0, 0);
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
