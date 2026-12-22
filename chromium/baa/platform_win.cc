// The Windows half of what internal.h and window.h declare for the platform, baa_run, and stubs
// for what baa has on macOS only. How the parts fit: PLAN-chromium.md, "Windows".

#include <windows.h>

#include <algorithm>
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "baa/baa.h"
#include "baa/internal.h"
#include "baa/window.h"
#include "base/auto_reset.h"
#include "base/base_switches.h"
#include "base/callback_list.h"
#include "base/check.h"
#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/message_loop/message_pump_win.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/baa_hooks.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/application_lifetime.h"
#include "chrome/browser/lifetime/termination_notification.h"
#include "chrome/browser/shell_integration_win.h"
#include "chrome/common/pref_names.h"
#include "components/input/native_web_keyboard_event.h"
#include "components/keep_alive_registry/keep_alive_types.h"
#include "components/keep_alive_registry/scoped_keep_alive.h"
#include "components/prefs/pref_service.h"
#include "components/startup_metric_utils/common/preread_experiment_group.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "ui/aura/window.h"
#include "ui/display/win/screen_win.h"
#include "ui/events/event.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/views/controls/webview/webview.h"
#include "ui/views/widget/desktop_aura/desktop_native_widget_aura.h"
#include "ui/views/widget/widget.h"
#include "ui/views/widget/widget_observer.h"
#include "ui/views/win/hwnd_util.h"

namespace sandbox {
struct SandboxInterfaceInfo;
}

extern "C" int __cdecl ChromeMain(HINSTANCE instance,
                                  sandbox::SandboxInterfaceInfo* sandbox_info,
                                  int64_t exe_entry_point_qpc_delta,
                                  int64_t preread_begin_ticks,
                                  int64_t preread_end_ticks,
                                  startup_metric_utils::PrereadExperimentGroup preread_group);

namespace {

// What chrome.exe would have passed to ChromeMain, which baa_run passes instead.
struct ExeArguments {
  HINSTANCE instance = nullptr;
  sandbox::SandboxInterfaceInfo* sandbox_info = nullptr;
  int64_t entry_point_qpc_delta = 0;
  int64_t preread_begin_ticks = 0;
  int64_t preread_end_ticks = 0;
  startup_metric_utils::PrereadExperimentGroup preread_group =
      startup_metric_utils::PrereadExperimentGroup::kUnknown;
} g_exe;

BaaWinLoop g_loop = {};
void* g_loop_ctx = nullptr;
DWORD g_ui_thread = 0;

bool PreTranslate(const MSG& msg) {
  // Chromium has UI pumps on other threads too.
  if (::GetCurrentThreadId() != g_ui_thread) {
    return false;
  }
  if (msg.message == WM_QUIT) {
    // gpui's quit is PostQuitMessage, and Chromium's pump ignores WM_QUIT. A quit goes through
    // Chrome, as ⌘Q does on macOS, so that pages get their beforeunload.
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&chrome::AttemptExit));
    return true;
  }
  return g_loop.pre_translate(g_loop_ctx, const_cast<MSG*>(&msg));
}

void MainLoopStarting() {
  // Chrome exits on Windows when its last Browser closes; baa runs with none.
  static base::NoDestructor<std::unique_ptr<ScopedKeepAlive>> keep_alive(
      std::make_unique<ScopedKeepAlive>(KeepAliveOrigin::APP_CONTROLLER,
                                        KeepAliveRestartOption::ENABLED));
  static base::NoDestructor<base::CallbackListSubscription> on_terminating(
      browser_shutdown::AddAppTerminatingCallback(base::BindOnce([] {
        // Posted: the last keep-alive ends the browser process, which is still telling its
        // observers that it terminates.
        base::SingleThreadTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE,
                                                                      std::move(*keep_alive));
      })));
  // Chrome's tray icon and start at login, for extensions that ask to run in the background: on
  // by default on Windows, absent on macOS.
  g_browser_process->local_state()->SetBoolean(prefs::kBackgroundModeEnabled, false);
  g_loop.started(g_loop_ctx);
}

base::RepeatingCallbackList<void(gfx::NativeView)>& PlaceWatchers() {
  static base::NoDestructor<base::RepeatingCallbackList<void(gfx::NativeView)>> watchers;
  return *watchers;
}

// The child HWND of one page. The app owns where it is, its size and whether it shows; this
// follows, and never changes any of them.
class PageHost : public content::WebContentsObserver, public views::WidgetObserver {
 public:
  explicit PageHost(content::WebContents* contents) : content::WebContentsObserver(contents) {
    widget_ = std::make_unique<views::Widget>();
    views::Widget::InitParams params(views::Widget::InitParams::CLIENT_OWNS_WIDGET,
                                     views::Widget::InitParams::TYPE_CONTROL);
    params.name = "BaaPage";
    params.activatable = views::Widget::InitParams::Activatable::kYes;
    // Born under HWND_MESSAGE (win-child-view.patch). A page opened in the background is laid out
    // at this size until the app first shows it.
    params.bounds = gfx::Rect(1024, 768);
    params.native_widget = new views::DesktopNativeWidgetAura(widget_.get());
    widget_->Init(std::move(params));
    // A TYPE_CONTROL window is created with WS_VISIBLE.
    widget_->Hide();
    web_view_ = widget_->SetContentsView(std::make_unique<views::WebView>());
    web_view_->SetWebContents(contents);
    observation_.Observe(widget_.get());
  }

  HWND hwnd() const { return views::HWNDForWidget(widget_.get()); }

  // The app moved, showed, hid or re-parented the view or a window it is in.
  void Follow() {
    FollowVisibility();
    RECT now;
    if (::GetWindowRect(hwnd(), &now) && !::EqualRect(&now, &screen_rect_)) {
      screen_rect_ = now;
      // Windows sends WM_MOVE for a move inside the parent only. Without it the page's popups
      // and its window.screenX stay where the window was.
      ::SendMessage(hwnd(), WM_MOVE, 0, 0);
    }
  }

  // content::WebContentsObserver:
  void WebContentsDestroyed() override;

  // views::WidgetObserver:
  void OnWidgetVisibilityChanged(views::Widget*, bool) override { FollowVisibility(); }
  void OnWidgetBoundsChanged(views::Widget*, const gfx::Rect&) override {
    PlaceWatchers().Notify(web_contents()->GetNativeView());
  }
  void OnWidgetDestroying(views::Widget*) override;

 private:
  // Widget::Show and Hide are what tell the page and the compositor; the HWND already is as they
  // want it.
  void FollowVisibility() {
    const bool shown = (::GetWindowLong(hwnd(), GWL_STYLE) & WS_VISIBLE) != 0;
    if (following_ || shown == widget_->GetNativeView()->TargetVisibility()) {
      return;
    }
    base::AutoReset<bool> following(&following_, true);
    if (shown) {
      widget_->ShowInactive();
    } else {
      widget_->Hide();
    }
  }

  std::unique_ptr<views::Widget> widget_;
  raw_ptr<views::WebView> web_view_ = nullptr;  // owned by the widget
  RECT screen_rect_ = {};
  bool following_ = false;
  base::ScopedObservation<views::Widget, views::WidgetObserver> observation_{this};
};

std::map<content::WebContents*, std::unique_ptr<PageHost>>& Hosts() {
  static base::NoDestructor<std::map<content::WebContents*, std::unique_ptr<PageHost>>> hosts;
  return *hosts;
}

void PageHost::WebContentsDestroyed() {
  observation_.Reset();
  web_view_ = nullptr;
  Hosts().erase(web_contents());  // deletes this
}

// The HWND goes before its page: the window it was in was destroyed, or Chrome closes every
// widget because it quits.
void PageHost::OnWidgetDestroying(views::Widget*) {
  content::WebContents* contents = web_contents();
  web_view_->SetWebContents(nullptr);
  web_view_ = nullptr;
  observation_.Reset();
  Observe(nullptr);
  auto host = Hosts().extract(contents);
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](std::unique_ptr<PageHost>, base::WeakPtr<content::WebContents> contents) {
                       BaaTab* tab = baa::TabFor(contents.get());
                       if (tab && !baa_is_quitting()) {
                         baa::SendTabState(tab);  // with a new view
                       }
                     },
                     std::move(host.mapped()), contents->GetWeakPtr()));
}

// Windows tells a child window nothing when a window above it moves, shows or changes parent.
void CALLBACK OnWindowEvent(HWINEVENTHOOK, DWORD, HWND window, LONG object, LONG, DWORD, DWORD) {
  if (object != OBJID_WINDOW || !window) {
    return;
  }
  std::vector<content::WebContents*> pages;
  for (auto& [contents, host] : Hosts()) {
    if (host->hwnd() == window || ::IsChild(window, host->hwnd())) {
      pages.push_back(contents);
    }
  }
  for (content::WebContents* contents : pages) {
    if (auto it = Hosts().find(contents); it != Hosts().end()) {
      it->second->Follow();
    }
  }
}

HWND RootOf(gfx::NativeView view) {
  HWND hwnd = views::HWNDForNativeView(view);
  return hwnd ? ::GetAncestor(hwnd, GA_ROOT) : nullptr;
}

}  // namespace

// For chrome.exe only (win-shell-loader.patch): called before the app's DLL is entered.
extern "C" __declspec(dllexport) void baa_set_exe_arguments(
    HINSTANCE instance,
    sandbox::SandboxInterfaceInfo* sandbox_info,
    int64_t entry_point_qpc_delta,
    int64_t preread_begin_ticks,
    int64_t preread_end_ticks,
    startup_metric_utils::PrereadExperimentGroup preread_group) {
  g_exe = {instance,           sandbox_info,     entry_point_qpc_delta,
           preread_begin_ticks, preread_end_ticks, preread_group};
}

int baa_run(const BaaWinLoop* loop, void* ctx) {
  CHECK(g_exe.sandbox_info) << "baa_run outside the exe that win-shell-loader.patch makes";
  CHECK(loop->pre_translate && loop->started);
  g_loop = *loop;
  g_loop_ctx = ctx;
  g_ui_thread = ::GetCurrentThreadId();
  base::g_baa_pre_translate = &PreTranslate;
  g_baa_main_loop_starting = &MainLoopStarting;
  return baa::RunChrome();
}

namespace baa {

void InstallPlatformApp(const std::vector<const char*>& argv) {
  // On Windows Init reads the process's own command line whatever it is given, and ChromeMain's
  // later Init is a no-op, so the app's argv replaces what it read.
  base::CommandLine::Init(0, nullptr);
  base::CommandLine::StringVector wide;
  for (const char* arg : argv) {
    wide.push_back(base::UTF8ToWide(arg));
  }
  base::CommandLine line(wide);
  // Chrome's occlusion tracker looks for its windows among the top-level ones only, so every page
  // would count as covered.
  // ponytail: a page fully behind another app's window keeps painting; the app can hide its view.
  std::string disabled = line.GetSwitchValueASCII(switches::kDisableFeatures);
  line.AppendSwitchASCII(switches::kDisableFeatures,
                         disabled.empty() ? "CalculateNativeWinOcclusion"
                                          : disabled + ",CalculateNativeWinOcclusion");
  *base::CommandLine::ForCurrentProcess() = line;
}

int ChromeMainWith(std::vector<const char*>&) {
  return ChromeMain(g_exe.instance, g_exe.sandbox_info, g_exe.entry_point_qpc_delta,
                    g_exe.preread_begin_ticks, g_exe.preread_end_ticks, g_exe.preread_group);
}

void* HostViewOf(content::WebContents* contents) {
  auto it = Hosts().find(contents);
  if (it == Hosts().end()) {
    if (contents->IsBeingDestroyed() || baa_is_quitting()) {
      return nullptr;
    }
    [[maybe_unused]] static const HWINEVENTHOOK hook = ::SetWinEventHook(
        EVENT_OBJECT_SHOW, EVENT_OBJECT_PARENTCHANGE, nullptr, &OnWindowEvent,
        ::GetCurrentProcessId(), ::GetCurrentThreadId(), WINEVENT_OUTOFCONTEXT);
    it = Hosts().emplace(contents, std::make_unique<PageHost>(contents)).first;
  }
  return it->second->hwnd();
}

void FocusPage(content::WebContents* contents) {
  // The HWND first: the page's focus counts only while its window has the keyboard.
  if (HWND hwnd = views::HWNDForNativeView(contents->GetNativeView())) {
    ::SetFocus(hwnd);
  }
  contents->Focus();
}

void* OsEventOf(const input::NativeWebKeyboardEvent& event) {
  if (!event.os_event || !event.os_event->HasNativeEvent()) {
    return nullptr;
  }
  // CHROME_MSG is base's name for MSG.
  return const_cast<CHROME_MSG*>(&event.os_event->native_event());
}

std::string MenuLabel(const std::u16string& label) {
  // "&&" is a literal ampersand; "(&X)" is how East Asian labels carry a mnemonic.
  std::u16string out;
  for (size_t i = 0; i < label.size(); ++i) {
    if (label[i] == u'(' && i + 3 < label.size() && label[i + 1] == u'&' && label[i + 3] == u')') {
      i += 3;
    } else if (label[i] != u'&') {
      out += label[i];
    } else if (i + 1 < label.size() && label[i + 1] == u'&') {
      out += u'&';
      ++i;
    }
  }
  return base::UTF16ToUTF8(out);
}

// BrowserCloseManager has taken the quit back already; only macOS has more to undo.
void CancelQuit() {}

void AskToBeDefaultBrowser() {
  // An app cannot make itself the default on Windows; this opens the system's settings.
  shell_integration::win::SetAsDefaultBrowserUsingSystemSettings(base::DoNothing());
}

gfx::NativeWindow WindowOf(gfx::NativeView view) {
  views::Widget* widget = view ? views::Widget::GetTopLevelWidgetForNativeView(view) : nullptr;
  return widget ? widget->GetNativeWindow() : gfx::NativeWindow();
}

gfx::Rect WindowBoundsOf(gfx::NativeView view) {
  HWND root = RootOf(view);
  RECT rect;
  return root && ::GetWindowRect(root, &rect)
             ? display::win::GetScreenWin()->ScreenToDIPRect(root, gfx::Rect(rect))
             : gfx::Rect();
}

bool WindowIsKey(gfx::NativeView view) {
  HWND root = RootOf(view);
  return root && ::GetActiveWindow() == root;
}

// On the screen, as on macOS: tab-dialog-manager-no-widget.patch and win-dialog-place.patch use it
// as it is.
gfx::Point DialogPositionOver(gfx::NativeView view, const gfx::Size& size) {
  if (!view) {
    return gfx::Point();
  }
  const gfx::Rect page = view->GetBoundsInScreen();
  return gfx::Point(page.x() + std::max(0, (page.width() - size.width()) / 2), page.y());
}

gfx::Size MaximumDialogSizeIn(gfx::NativeView view) {
  return view ? view->bounds().size() : gfx::Size();
}

base::ScopedClosureRunner WatchPlaceOf(gfx::NativeView view, base::RepeatingClosure moved) {
  auto subscription = PlaceWatchers().Add(base::BindRepeating(
      [](uintptr_t watched, const base::RepeatingClosure& moved, gfx::NativeView view) {
        if (reinterpret_cast<uintptr_t>(view) == watched) {
          moved.Run();
        }
      },
      reinterpret_cast<uintptr_t>(view), std::move(moved)));
  return base::ScopedClosureRunner(
      base::BindOnce([](base::CallbackListSubscription) {}, std::move(subscription)));
}

// baa draws history swipes on macOS only; here Chrome's own gesture stays.
void KeepPicture(content::WebContents*) {}
void ForgetPictures(content::WebContents*) {}
void InstallSwipeHook() {}

}  // namespace baa

void baa_set_swipe_sheet(bool) {}
