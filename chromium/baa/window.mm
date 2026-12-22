// baa::Window: the BrowserWindow behind every baa Browser.
// PLAN-chromium-phase3.md "baa::Window".

#import <Cocoa/Cocoa.h>

#include <utility>

#include "baa/internal.h"
#include "baa/window.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/extensions/commands/command_service.h"
#include "chrome/browser/extensions/extension_keybinding_registry.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/tab_list/tab_list_interface.h"
#include "chrome/browser/ui/browser_active_state_manager/browser_active_state_manager.h"
#include "chrome/browser/ui/browser_manager_service.h"
#include "chrome/browser/ui/browser_window/public/browser_collection.h"
#include "chrome/browser/ui/browser_window/public/profile_browser_collection.h"
#include "chrome/browser/ui/browser_window/public/browser_window_features.h"
#include "chrome/browser/ui/browser_web_contents_delegate/baa_target_url_hook.h"
#include "chrome/browser/ui/exclusive_access/exclusive_access_bubble.h"
#include "chrome/browser/ui/exclusive_access/exclusive_access_manager.h"
#include "chrome/browser/ui/find_bar/find_bar.h"
#include "chrome/browser/ui/views/bubble_anchor_util_views.h"
#include "chrome/browser/ui/unload_controller.h"
#include "chrome/browser/ui/extensions/extensions_container.h"
#include "components/input/native_web_keyboard_event.h"
#include "ui/base/unowned_user_data/scoped_unowned_user_data.h"
#include "third_party/blink/public/common/input/web_input_event.h"
#include "ui/events/keycodes/keyboard_codes.h"
#include "content/public/browser/keyboard_event_processing_result.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/accelerators/command.h"
#include "ui/base/mojom/window_show_state.mojom.h"
#include "ui/color/color_provider_key.h"
#include "ui/color/color_provider_manager.h"
#include "ui/content_accelerators/accelerator_util.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/mac/coordinate_conversion.h"
#include "ui/gfx/range/range.h"
#include "ui/gfx/native_ui_types.h"
#include "url/gurl.h"

namespace baa {

namespace {

// The window Chrome treats as active (last-active Browser, "current window"
// for extensions, the foremost tab for JS dialogs). One at a time.
Window* g_active = nullptr;

// Live windows, to find the one of a Browser.
std::vector<Window*>& Windows() {
  static base::NoDestructor<std::vector<Window*>> windows;
  return *windows;
}

// FindBar is never shown (baa finds through FindTabHelper); Chrome only needs
// a non-null object when IDC_FIND runs or a tab with an active find moves.
class StubFindBar : public FindBar {
 public:
  FindBarController* GetFindBarController() const override { return controller_; }
  void SetFindBarController(FindBarController* c) override { controller_ = c; }
  void Show(bool, bool) override {}
  void Hide(bool) override {}
  void SetFocusAndSelection() override {}
  void ClearResults(const find_in_page::FindNotificationDetails&) override {}
  void StopAnimation() override {}
  void MoveWindowIfNecessary() override {}
  void SetFindTextAndSelectedRange(const std::u16string&,
                                   const gfx::Range&) override {}
  std::u16string_view GetFindText() const override { return {}; }
  gfx::Range GetSelectedRange() const override { return gfx::Range(); }
  bool IsMatchCase() const override { return false; }
  void SetMatchCase(bool) override {}
  void UpdateUIForFindResult(const find_in_page::FindNotificationDetails&,
                             const std::u16string&) override {}
  void AudibleAlert() override {}
  bool IsFindBarVisible() const override { return false; }
  void RestoreSavedFocus() override {}
  bool HasGlobalFindPasteboard() const override { return false; }
  void UpdateFindBarForChangedWebContents() override {}
  bool CanPopulateFromSelectedText() override { return false; }
  const FindBarTesting* GetFindBarTesting() const override { return nullptr; }
  bool HasFocus() const override { return false; }
  void CloseOverlappingBubbles() override {}
  views::Widget* GetHostWidget() override { return nullptr; }

 private:
  raw_ptr<FindBarController> controller_ = nullptr;
};

}  // namespace

// ExtensionKeybindingRegistryViews without views: the window's key handling asks it.
class Keybindings final : public extensions::ExtensionKeybindingRegistry {
 public:
  explicit Keybindings(BrowserWindowInterface* browser)
      : ExtensionKeybindingRegistry(browser->GetProfile(), TabListInterface::From(browser),
                                    extensions::ExtensionKeybindingRegistry::ALL_EXTENSIONS) {
    Init();
  }

  // True when an extension's command took the key.
  bool Handle(const ui::Accelerator& accelerator) { return NotifyEventTargets(accelerator); }
  // As if its shortcut were pressed: grants activeTab and fires commands.onCommand.
  void Run(const extensions::ExtensionId& extension_id, const std::string& command) {
    CommandExecuted(extension_id, command, ui::Accelerator());
  }

 private:
  // extensions::ExtensionKeybindingRegistry:
  bool PopulateCommands(const extensions::Extension* extension, ui::CommandMap* commands) override {
    if (!extensions::CommandService::Get(browser_context())
             ->GetNamedCommands(extension->id(), extensions::CommandService::ACTIVE,
                                extensions::CommandService::REGULAR, commands)) {
      return false;
    }
    // ponytail: no media keys. Watching them takes a system-wide event tap (and the
    // Accessibility permission), for a key the page's media session already gets.
    std::erase_if(*commands, [](const auto& entry) { return entry.second.accelerator().IsMediaKey(); });
    return !commands->empty();
  }
  bool RegisterAccelerator(const ui::Accelerator&, const extensions::ExtensionId&, const std::string&) override {
    return true;
  }
};

class Window::StubLocationBar : public LocationBar {
   public:
    StubLocationBar() : LocationBar(/*command_updater=*/nullptr) {}
    StubLocationBar(const StubLocationBar&) = delete;
    StubLocationBar& operator=(const StubLocationBar&) = delete;
    ~StubLocationBar() override = default;

    // LocationBar:
    void FocusLocation(bool select_all, bool clear_focus_if_failed) override {}
    void FocusSearch() override {}
    void UpdateFocusBehavior(bool toolbar_visible) override {}
    void UpdateContentSettingsIcons() override {}
    void SaveStateToContents(content::WebContents* contents) override {}
    void Revert() override {}
    OmniboxView* GetOmniboxView() override;
    OmniboxPopupView* GetOmniboxPopupView() override;
    OmniboxController* GetOmniboxController() override;
    bool ShouldCloseOmniboxPopup(ui::MouseEvent* event) override;
    ChipController* GetChipController() override;
    LocationBarTesting* GetLocationBarForTesting() override;
    LocationBarModel* GetLocationBarModel() override;
    content::WebContents* GetWebContents() override;
    std::optional<bubble_anchor_util::AnchorConfiguration> GetChipAnchor()
        override;
    void OnChanged() override {}
    void UpdateWithoutTabRestore() override {}
    ui::TrackedElement* GetAnchorOrNull() override;
    BrowserWindowInterface* GetBrowser() override;
    Profile* GetProfile() override;
    bool IsInitialized() const override;
    bool IsVisible() const override;
    bool IsDrawn() const override;
    bool IsFullscreen() const override;
    bool IsEditingOrEmpty() const override;
    bool IsMouseHovered() const override;
    bool IsFocusWithin() const override;
    void InvalidateLayout() override {}
    gfx::Rect Bounds() const override;
    gfx::Rect BoundsInScreen() const override;
    gfx::Size MinimumSize() const override;
    gfx::Size PreferredSize() const override;
    void Update(content::WebContents* contents) override {}
    void ResetTabState(content::WebContents* contents) override {}
    bool HasSecurityStateChanged() override;
    void AnnounceAlert(const std::u16string& announcement) override {}
};

OmniboxView* Window::StubLocationBar::GetOmniboxView() {
  return nullptr;
}

OmniboxPopupView* Window::StubLocationBar::GetOmniboxPopupView() {
  return nullptr;
}

OmniboxController* Window::StubLocationBar::GetOmniboxController() {
  return nullptr;
}

bool Window::StubLocationBar::ShouldCloseOmniboxPopup(
    ui::MouseEvent* event) {
  return false;
}

ChipController* Window::StubLocationBar::GetChipController() {
  return nullptr;
}

LocationBarTesting*
Window::StubLocationBar::GetLocationBarForTesting() {
  return nullptr;
}

LocationBarModel* Window::StubLocationBar::GetLocationBarModel() {
  return nullptr;
}

content::WebContents* Window::StubLocationBar::GetWebContents() {
  return nullptr;
}

std::optional<bubble_anchor_util::AnchorConfiguration>
Window::StubLocationBar::GetChipAnchor() {
  return {};
}

ui::TrackedElement* Window::StubLocationBar::GetAnchorOrNull() {
  return nullptr;
}

BrowserWindowInterface* Window::StubLocationBar::GetBrowser() {
  return nullptr;
}

Profile* Window::StubLocationBar::GetProfile() {
  return nullptr;
}

bool Window::StubLocationBar::IsInitialized() const {
  return true;
}

bool Window::StubLocationBar::IsVisible() const {
  return true;
}

bool Window::StubLocationBar::IsDrawn() const {
  return true;
}

bool Window::StubLocationBar::IsFullscreen() const {
  return false;
}

bool Window::StubLocationBar::IsEditingOrEmpty() const {
  return false;
}

bool Window::StubLocationBar::IsMouseHovered() const {
  return false;
}

bool Window::StubLocationBar::IsFocusWithin() const {
  return false;
}

gfx::Rect Window::StubLocationBar::Bounds() const {
  return gfx::Rect();
}

gfx::Rect Window::StubLocationBar::BoundsInScreen() const {
  return gfx::Rect();
}

gfx::Size Window::StubLocationBar::MinimumSize() const {
  return gfx::Size();
}

gfx::Size Window::StubLocationBar::PreferredSize() const {
  return gfx::Size();
}

bool Window::StubLocationBar::HasSecurityStateChanged() {
  return false;
}
ui::ZOrderLevel Window::GetZOrderLevel() const {
  return ui::ZOrderLevel::kNormal;
}

bool Window::IsOnCurrentWorkspace() const {
  return true;
}

bool Window::IsVisibleOnScreen() const {
  return true;
}

void Window::SetTopControlsShownRatio(
    content::WebContents* web_contents,
    float ratio) {}

bool Window::DoBrowserControlsShrinkRendererSize(
    const content::WebContents* contents) const {
  return false;
}

ui::NativeTheme* Window::GetNativeTheme() {
  return nullptr;
}

const ui::ThemeProvider* Window::GetThemeProvider() const {
  return nullptr;
}

const ui::ColorProvider* Window::GetColorProvider() const {
  return ui::ColorProviderManager::Get().GetColorProviderFor(
      ui::ColorProviderKey());
}

int Window::GetTopControlsHeight() const {
  return 0;
}

void Window::SetTopControlsGestureScrollInProgress(
    bool in_progress) {}

std::vector<StatusBubble*> Window::GetStatusBubbles() {
  return {};
}

gfx::Rect Window::GetRestoredBounds() const {
  return gfx::Rect();
}

ui::mojom::WindowShowState Window::GetRestoredState() const {
  return ui::mojom::WindowShowState::kDefault;
}

gfx::Size Window::GetContentsSize() const {
  return gfx::Size();
}

void Window::SetContentsSize(const gfx::Size& size) {}

bool Window::IsMaximized() const {
  return false;
}

bool Window::IsMinimized() const {
  return false;
}

bool Window::GetCanResize() {
  return false;
}

ui::mojom::WindowShowState Window::GetWindowShowState() const {
  return ui::mojom::WindowShowState::kDefault;
}

bool Window::IsFullscreen() const {
  return fullscreen_;
}

bool Window::UpdateToolbarSecurityState() {
  return false;
}

// `contents` is null unless Chrome restores a saved toolbar state; the URL
// change is always the active tab's.
void Window::UpdateToolbar(content::WebContents* contents) {
  SendTabState(TabFor(browser_->GetTabStripModel()->GetActiveWebContents()));
}

void Window::ResetToolbarTabState(content::WebContents* contents) {
  SendTabState(TabFor(contents));
}

ui::AcceleratorProvider* Window::GetAcceleratorProvider() {
  return nullptr;
}

PinnedToolbarActions* Window::GetPinnedToolbarActions() {
  return nullptr;
}

autofill::AutofillBubbleHandler* Window::GetAutofillBubbleHandler() {
  return nullptr;
}

bool Window::IsToolbarVisible() const {
  return false;
}

bool Window::IsToolbarShowing() const {
  return false;
}

bool Window::IsLocationBarVisible() const {
  return false;
}

bool Window::IsUnframedModeEnabled() const {
  return false;
}

BrowserView* Window::AsBrowserView() {
  return nullptr;
}

ShowTranslateBubbleResult Window::ShowTranslateBubble(
    content::WebContents* contents,
    translate::TranslateStep step,
    const std::string& source_language,
    const std::string& target_language,
    translate::TranslateErrors error_type,
    bool is_user_gesture) {
  return ShowTranslateBubbleResult::kSuccess;
}

DownloadBubbleUIController* Window::GetDownloadBubbleUIController() {
  return nullptr;
}

std::string Window::GetWorkspace() const {
  return std::string();
}

bool Window::IsVisibleOnAllWorkspaces() const {
  return false;
}

std::unique_ptr<content::EyeDropper> Window::OpenEyeDropper(
    content::RenderFrameHost* frame,
    content::EyeDropperListener* listener) {
  return nullptr;
}

namespace {

// The views dialogs of M2 (HTTP auth, install prompts) become top-level
// windows that are not children of ours, so the position is in screen
// coordinates: centred at the top of the page.
gfx::Point DialogPositionOver(NSView* view, const gfx::Size& size) {
  if (!view || !view.window) {
    return gfx::Point();
  }
  NSRect in_window = [view convertRect:view.bounds toView:nil];
  gfx::Rect screen = gfx::ScreenRectFromNSRect([view.window convertRectToScreen:in_window]);
  return gfx::Point(screen.x() + std::max(0, (screen.width() - size.width()) / 2), screen.y());
}

gfx::Size MaximumDialogSizeIn(NSView* view) {
  return view ? gfx::Size(view.bounds.size.width, view.bounds.size.height) : gfx::Size();
}

}  // namespace

// security: Chrome anchors a tab-modal dialog on the tab that asked. The app may show a page that
// is not the window's active tab (a Peek, lil-baa), so the active tab's view would put one page's
// dialog over another page.
class Window::ContentsDialogHost : public web_modal::WebContentsModalDialogHost,
                                   public content::WebContentsObserver {
 public:
  ContentsDialogHost(Window* owner, content::WebContents* wc)
      : content::WebContentsObserver(wc), owner_(owner) {
    NSView* view = View();
    view.postsFrameChangedNotifications = YES;
    // The app moves and resizes page views itself; the dialog follows.
    frame_watch_ = [NSNotificationCenter.defaultCenter
        addObserverForName:NSViewFrameDidChangeNotification
                    object:view
                     queue:nil
                usingBlock:^(NSNotification*) {
                  NotifyPositionRequiresUpdate();
                }];
    // A dialog shown while our window was on another Space is no child window
    // (dialog-child-window.patch), so it does not move with ours by itself.
    window_watch_ = [NSNotificationCenter.defaultCenter
        addObserverForName:NSWindowDidMoveNotification
                    object:nil
                     queue:nil
                usingBlock:^(NSNotification* note) {
                  if (note.object == View().window) {
                    NotifyPositionRequiresUpdate();
                  }
                }];
  }
  ~ContentsDialogHost() override {
    [NSNotificationCenter.defaultCenter removeObserver:frame_watch_];
    [NSNotificationCenter.defaultCenter removeObserver:window_watch_];
    for (auto& observer : observers_) {
      observer.OnHostDestroying();
    }
  }

  gfx::NativeView GetHostView() const override { return gfx::NativeView(View()); }
  gfx::Point GetDialogPosition(const gfx::Size& size) override {
    return DialogPositionOver(View(), size);
  }
  gfx::Size GetMaximumDialogSize() override { return MaximumDialogSizeIn(View()); }
  // As in Chrome: a page in a window behind another does not take the keyboard with a dialog.
  bool ShouldActivateDialog() const override { return View().window.keyWindow; }
  void AddObserver(web_modal::ModalDialogHostObserver* observer) override {
    observers_.AddObserver(observer);
  }
  void RemoveObserver(web_modal::ModalDialogHostObserver* observer) override {
    observers_.RemoveObserver(observer);
  }
  void NotifyPositionRequiresUpdate() override {
    for (auto& observer : observers_) {
      observer.OnPositionRequiresUpdate();
    }
  }

  // Deletes this.
  void WebContentsDestroyed() override { owner_->dialog_hosts_.erase(web_contents()); }

 private:
  NSView* View() const {
    content::WebContents* wc = web_contents();
    return wc ? wc->GetNativeView().GetNativeNSView() : nil;
  }

  const raw_ptr<Window> owner_;  // owns this
  id frame_watch_ = nil;
  id window_watch_ = nil;
  base::ObserverList<web_modal::ModalDialogHostObserver> observers_;
};

Window::Window(BrowserWindowInterface* browser, bool hidden)
    : browser_(browser), location_bar_(std::make_unique<StubLocationBar>()), hidden_(hidden) {
  // Without one registered, extension context menus and the CDP extensions
  // handler dereference null.
  // A close the user cancelled (beforeunload "Stay") leaves the window usable and closable again.
  close_cancelled_ = browser->RegisterBrowserCloseCancelled(
      base::BindRepeating([](Window* self, BrowserWindowInterface*, BrowserWindowInterface::ClosingStatus) { self->closing_ = false; },
                          base::Unretained(this)));
  extensions_container_ = MakeExtensionsContainer(browser);
  extensions_registration_ = std::make_unique<ui::ScopedUnownedUserData<ExtensionsContainer>>(
      browser->GetUnownedUserDataHost(), *extensions_container_);
  // The Browser's TabStripModel exists already (browser.cc builds it before
  // the window), so nothing is missed.
  browser->GetTabStripModel()->AddObserver(this);
  if (!hidden) {
    keybindings_ = std::make_unique<Keybindings>(browser);
  }
  Windows().push_back(this);
}

Window::~Window() {
  keybindings_.reset();  // before the Browser's TabListInterface it holds
  for (auto& observer : observers_) {
    observer.OnHostDestroying();
  }
  if (g_active == this) {
    g_active = nullptr;
  }
  std::erase(Windows(), this);
  // BrowserWindow implementations are expected to call this before destruction.
  browser_->GetFeatures().TearDownPreBrowserWindowDestruction();
}

// static
BrowserWindow* Window::Create(BrowserWindowInterface* browser,
                              bool user_gesture) {
  switch (browser->GetType()) {
    case BrowserWindowInterface::TYPE_NORMAL:
    case BrowserWindowInterface::TYPE_POPUP:
      return new Window(browser);
    case BrowserWindowInterface::TYPE_DEVTOOLS:
      // Docked: the app shows the front-end. Otherwise Chrome's views window.
      return DevtoolsDocking() ? new Window(browser, /*hidden=*/true) : nullptr;
    default:
      return nullptr;
  }
}

bool IsOurBrowser(BrowserWindowInterface* browser) {
  for (Window* window : Windows()) {
    if (window->browser() == browser) {
      return true;
    }
  }
  return false;
}

bool BrowserIsClosing(BrowserWindowInterface* browser) {
  for (Window* window : Windows()) {
    if (window->browser() == browser) {
      return window->closing();
    }
  }
  return true;  // not ours any more
}

void DestroyBrowsersOf(Profile* profile) {
  std::vector<BrowserWindowInterface*> doomed;
  // Ours, then Chrome's own (a DevTools window, a popup): every Browser of the
  // profile must be gone before an OTR profile is destroyed.
  if (auto* collection = ProfileBrowserCollection::GetForProfile(profile)) {
    collection->ForEach(
        [&](BrowserWindowInterface* browser) {
          doomed.push_back(browser);
          return true;
        },
        BrowserCollection::Order::kCreation);
  }
  for (Window* window : Windows()) {
    if (window->browser()->GetProfile() == profile &&
        std::find(doomed.begin(), doomed.end(), window->browser()) == doomed.end()) {
      doomed.push_back(window->browser());
    }
  }
  for (BrowserWindowInterface* browser : doomed) {
    // Tabs first: the Browser must be empty to be destroyed.
    TabStripModel* model = browser->GetTabStripModel();
    while (model->count() > 0) {
      model->DetachAndDeleteWebContentsAt(model->count() - 1);
    }
    BrowserManagerService::SynchronouslyDestroyBrowser(browser);
  }
}

void ActivateBrowser(BrowserWindowInterface* browser) {
  for (Window* window : Windows()) {
    if (window->browser() == browser) {
      window->Activate();
      return;
    }
  }
}

void Window::DeleteBrowserWindow() {
  delete this;
}

// Browser::TabStripEmpty calls this from inside a tab strip notification, and
// UnloadController closes tabs and schedules the Browser's deletion; neither
// may run in that stack, so it is posted. Calls after the first are no-ops.
void Window::Close() {
  if (closing_) {
    return;
  }
  closing_ = true;
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE,
      base::BindOnce(
          [](base::WeakPtr<Window> window) {
            if (!window) {
              return;
            }
            UnloadController::From(window->browser_)->OnWindowClosing();
          },
          weak_factory_.GetWeakPtr()));
}

bool Window::IsVisible() const {
  return true;
}

void Window::Activate() {
  if (hidden_) {
    return;  // extensions' "current window" must stay the page's
  }
  if (g_active == this) {
    return;
  }
  if (g_active) {
    Window* previous = std::exchange(g_active, nullptr);
    BrowserActiveStateManager::From(previous->browser_)->DidBecomeInactive();
  }
  g_active = this;
  BrowserActiveStateManager::From(browser_)->DidBecomeActive();
}

void Window::Deactivate() {
  if (g_active == this) {
    g_active = nullptr;
    BrowserActiveStateManager::From(browser_)->DidBecomeInactive();
  }
}

bool Window::IsActive() const {
  return g_active == this;
}

bool Window::IsTabStripEditable() const {
  return true;
}
void Window::DisableTabStripEditingForTesting() {}

NSView* Window::ActiveView() const {
  content::WebContents* contents =
      browser_->GetTabStripModel()->GetActiveWebContents();
  return contents ? contents->GetNativeView().GetNativeNSView() : nil;
}

gfx::NativeWindow Window::GetNativeWindow() const {
  return gfx::NativeWindow(ActiveView().window);
}

gfx::Rect Window::GetBounds() const {
  NSWindow* window = ActiveView().window;
  return window ? gfx::ScreenRectFromNSRect(window.frame) : gfx::Rect();
}

LocationBar* Window::GetLocationBar() const {
  return location_bar_.get();
}

std::unique_ptr<FindBar> Window::CreateFindBar() {
  return std::make_unique<StubFindBar>();
}

void Window::ConfirmBrowserCloseWithPendingDownloads(
    int,
    UnloadController::DownloadCloseType,
    base::OnceCallback<void(bool)> callback) {
  // Never asking: the UnloadController waits on this for a close to finish.
  std::move(callback).Run(true);
}

// The app's shortcuts get the first look, as with CEF's on_pre_key_event.
// Then extensions' shortcuts, so baa's win a conflict, still before the page as in Chrome. Not
// through OfferKey's filter: an extension's shortcut may be Option-only.
content::KeyboardEventProcessingResult Window::PreHandleKeyboardEvent(
    const input::NativeWebKeyboardEvent& event) {
  if (OfferKey(event, false)) {
    return content::KeyboardEventProcessingResult::HANDLED;
  }
  if (keybindings_ && event.GetType() == blink::WebInputEvent::Type::kRawKeyDown &&
      keybindings_->Handle(::ui::GetAcceleratorFromNativeWebKeyboardEvent(event))) {
    return content::KeyboardEventProcessingResult::HANDLED;
  }
  return content::KeyboardEventProcessingResult::NOT_HANDLED;
}

bool Window::HandleKeyboardEvent(const input::NativeWebKeyboardEvent& event) {
  return OfferKey(event, true);
}

web_modal::WebContentsModalDialogHost* Window::GetWebContentsModalDialogHost() {
  return this;
}

web_modal::WebContentsModalDialogHost* Window::GetWebContentsModalDialogHostFor(
    content::WebContents* wc) {
  if (!wc) {
    return this;
  }
  auto& host = dialog_hosts_[wc];
  if (!host) {
    host = std::make_unique<ContentsDialogHost>(this, wc);
  }
  return host.get();
}

// Browser-modal dialogs (the install prompt's sheet). With a null host every
// views dialog CHECKs; with this one they show as loose windows.
gfx::NativeView Window::GetHostView() const {
  return gfx::NativeView(ActiveView());
}

gfx::Point Window::GetDialogPosition(const gfx::Size& size) {
  return DialogPositionOver(ActiveView(), size);
}

gfx::Size Window::GetMaximumDialogSize() {
  return MaximumDialogSizeIn(ActiveView());
}

void Window::AddObserver(web_modal::ModalDialogHostObserver* observer) {
  observers_.AddObserver(observer);
}

void Window::RemoveObserver(web_modal::ModalDialogHostObserver* observer) {
  observers_.RemoveObserver(observer);
}

ExclusiveAccessContext* Window::GetExclusiveAccessContext() {
  return this;
}
Profile* Window::GetProfile() {
  return browser_->GetProfile();
}
// ponytail: Chrome is told "fullscreen" at once, not after the app window's animation; the page
// lays out once at the old size meanwhile.
void Window::EnterFullscreen(const url::Origin& origin,
                             ExclusiveAccessBubbleType,
                             FullscreenTabParams) {
  if (fullscreen_) {
    return;
  }
  fullscreen_ = true;
  fullscreen_origin_ = origin;
  fullscreen_tab_ = baa::IdOf(baa::TabFor(GetWebContentsForExclusiveAccess()));
  baa::Callbacks().fullscreen(baa::CallbackContext(), fullscreen_tab_, true);
  NotifyFullscreenChanged();
}
void Window::ExitFullscreen() {
  if (!fullscreen_) {
    return;
  }
  fullscreen_ = false;
  fullscreen_origin_ = url::Origin();
  baa::Callbacks().fullscreen(baa::CallbackContext(), fullscreen_tab_, false);
  NotifyFullscreenChanged();
}
// Chrome's controller waits for this call before it counts the window as (not) fullscreen.
void Window::NotifyFullscreenChanged() {
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](base::WeakPtr<Window> self) {
                       // Null in a Browser's teardown: its features go before its window.
                       auto* manager = self ? ExclusiveAccessManager::From(self->browser_) : nullptr;
                       if (manager) {
                         manager->fullscreen_controller()->WindowFullscreenStateChanged();
                       }
                     },
                     weak_factory_.GetWeakPtr()));
}
// security: Chrome's exclusive access bubble ("x.com is now full screen, press Esc"), drawn by
// the app from exclusive_access. Follows BrowserView's ExclusiveAccessContextImpl and
// ExclusiveAccessBubbleViews: shown for kShowTime, re-shown on input after kSnoozeTime idle,
// and `first_hide_callback` runs at most once (pointer lock reads kTimeout as "the user saw it").
void Window::UpdateExclusiveAccessBubble(
    const ExclusiveAccessBubbleParams& params,
    ExclusiveAccessBubbleHideCallback first_hide_callback) {
  if (params.type == EXCLUSIVE_ACCESS_BUBBLE_TYPE_NONE) {
    // A download-only notice keeps the current one (the app has its own tray); else it hides.
    if (first_hide_callback) {
      std::move(first_hide_callback).Run(ExclusiveAccessBubbleHideReason::kNotShown);
    }
    if (!params.has_download) {
      HideBubble();
    }
    return;
  }
  if (params.type == bubble_type_ && params.origin == bubble_origin_ && !params.force_update &&
      bubble_timer_.IsRunning()) {
    return;  // as Chrome: the new callback is dropped unrun
  }
  RunBubbleHideCallback(ExclusiveAccessBubbleHideReason::kInterrupted);
  bubble_hide_callback_ = std::move(first_hide_callback);
  bubble_type_ = params.type;
  bubble_origin_ = params.origin;
  ShowBubble();
}
void Window::ShowBubble() {
  const ExclusiveAccessBubbleType type = bubble_type_;
  int kind = type == EXCLUSIVE_ACCESS_BUBBLE_TYPE_KEYBOARD_LOCK_EXIT_INSTRUCTION ? BAA_EXCLUSIVE_KEYBOARD_LOCK
             : type == EXCLUSIVE_ACCESS_BUBBLE_TYPE_POINTERLOCK_EXIT_INSTRUCTION ? BAA_EXCLUSIVE_POINTER_LOCK
                                                                                  : BAA_EXCLUSIVE_FULLSCREEN;
  // Chrome's bubble has no origin for browser or extension fullscreen; the one that entered
  // fullscreen is still the one to name.
  const url::Origin& origin = bubble_origin_.opaque() && fullscreen_ ? fullscreen_origin_ : bubble_origin_;
  std::string text = origin.opaque() ? std::string() : origin.Serialize();
  bubble_tab_ = baa::IdOf(baa::TabFor(GetWebContentsForExclusiveAccess()));
  // Unretained: the timer is a member, so it cannot fire after this is gone.
  bubble_timer_.Start(FROM_HERE, ExclusiveAccessBubble::kShowTime,
                      base::BindOnce(&Window::RunBubbleHideCallback, base::Unretained(this),
                                     ExclusiveAccessBubbleHideReason::kTimeout));
  bubble_snooze_until_ = base::TimeTicks::Now() + ExclusiveAccessBubble::kSnoozeTime;
  baa::Callbacks().exclusive_access(baa::CallbackContext(), bubble_tab_, text.c_str(), kind);
}
void Window::HideBubble() {
  if (bubble_type_ == EXCLUSIVE_ACCESS_BUBBLE_TYPE_NONE) {
    return;
  }
  bubble_type_ = EXCLUSIVE_ACCESS_BUBBLE_TYPE_NONE;
  bubble_origin_ = url::Origin();
  bubble_timer_.Stop();
  RunBubbleHideCallback(ExclusiveAccessBubbleHideReason::kInterrupted);
  baa::Callbacks().exclusive_access(baa::CallbackContext(), bubble_tab_, "", BAA_EXCLUSIVE_NONE);
}
void Window::RunBubbleHideCallback(ExclusiveAccessBubbleHideReason reason) {
  // security: as ExclusiveAccessBubbleViews::Hide, a notice a menu may have covered does not
  // count as seen, or the page could take the pointer silently next time.
  if (reason == ExclusiveAccessBubbleHideReason::kTimeout && baa::MenuOpen(bubble_tab_)) {
    reason = ExclusiveAccessBubbleHideReason::kInterrupted;
  }
  if (bubble_hide_callback_) {
    std::move(bubble_hide_callback_).Run(reason);
  }
}
bool Window::IsExclusiveAccessBubbleDisplayed() const {
  return bubble_timer_.IsRunning();
}
void Window::OnExclusiveAccessUserInput() {
  if (bubble_type_ != EXCLUSIVE_ACCESS_BUBBLE_TYPE_NONE && !bubble_timer_.IsRunning() &&
      base::TimeTicks::Now() > bubble_snooze_until_) {
    ShowBubble();
  }
  bubble_snooze_until_ = base::TimeTicks::Now() + ExclusiveAccessBubble::kSnoozeTime;
}
content::WebContents* Window::GetWebContentsForExclusiveAccess() {
  return browser_->GetTabStripModel()->GetActiveWebContents();
}
bool Window::CanUserEnterFullscreen() const {
  return true;
}
bool Window::CanUserExitFullscreen() const {
  return true;
}

void Window::OnTabStripModelChanged(TabStripModel* model,
                                    const TabStripModelChange& change,
                                    const TabStripSelectionChange& selection) {
  switch (change.type()) {
    case TabStripModelChange::kInserted:
      for (const auto& inserted : change.GetInsert()->contents) {
        OnTabInserted(model, inserted.tab, inserted.index,
                      /*background=*/inserted.contents !=
                          model->GetActiveWebContents());
      }
      break;
    case TabStripModelChange::kRemoved:
      for (const auto& removed : change.GetRemove()->contents) {
        OnTabRemoved(removed.tab, removed.remove_reason);
      }
      break;
    case TabStripModelChange::kReplaced: {
      const auto* replace = change.GetReplace();
      OnTabReplaced(replace->tab, replace->new_contents);
      break;
    }
    default:
      break;
  }
}


// The app's shortcuts get the first look, as with CEF's on_pre_key_event;
// Escape too, so an overlay over the page can close.
bool OfferKey(const input::NativeWebKeyboardEvent& event, bool after_page) {
  if (event.GetType() != blink::WebInputEvent::Type::kRawKeyDown) {
    return false;
  }
  const int shortcut =
      blink::WebInputEvent::kMetaKey | blink::WebInputEvent::kControlKey;
  if (!(event.GetModifiers() & shortcut) &&
      event.windows_key_code != ::ui::VKEY_ESCAPE) {
    return false;
  }
  NSEvent* ns_event = event.os_event.Get();
  if (!ns_event) {
    return false;
  }
  return Callbacks().key(CallbackContext(), (__bridge void*)ns_event,
                         after_page);
}

namespace {

// Chrome's status bubble, drawn by the app: the link under the pointer in one of its pages.
bool TargetUrl(content::WebContents* source, const GURL& url) {
  BaaTab* tab = TabFor(source);
  if (!tab) {
    return false;
  }
  if (TabAnnounced(tab)) {
    // A renderer can hover a link of any length; the app only shows it.
    std::string spec = url.is_valid() ? url.spec() : std::string();
    if (spec.size() > 2048) {
      spec.resize(2048);
    }
    Callbacks().target_url(CallbackContext(), IdOf(tab), spec.c_str());
  }
  return true;
}

}  // namespace

bool RunExtensionCommand(BrowserWindowInterface* browser, const std::string& extension_id,
                         const std::string& command) {
  for (Window* window : Windows()) {
    if (window->browser() == browser && window->keybindings()) {
      window->keybindings()->Run(extension_id, command);
      return true;
    }
  }
  return false;
}

void InstallTargetUrlHook() {
  g_baa_target_url = &TargetUrl;
}

}  // namespace baa
