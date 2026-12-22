// Start-up and shutdown, the same on every platform (app_mac.mm and platform_win.cc hold the run
// loop's side). See PLAN-chromium-phase3.md.

#include <vector>

#include "baa/baa.h"
#include "baa/internal.h"
#include "baa/window.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/no_destructor.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/shell_integration.h"
#include "chrome/common/chrome_constants.h"
#include "chrome/common/pref_names.h"
#include "chrome/browser/ui/extensions/extension_install_ui.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "chrome/browser/lifetime/termination_notification.h"
#include "chrome/browser/ui/views/frame/baa_browser_window_hook.h"
#include "content/public/browser/render_frame_host.h"

namespace {
std::vector<const char*>* g_argv = nullptr;
int g_exit_code = 0;
BaaCallbacks g_callbacks = {};
void* g_ctx = nullptr;
bool g_terminating = false;
PrefChangeRegistrar& PinRegistrar() {
  static base::NoDestructor<PrefChangeRegistrar> pin;
  return *pin;
}
}  // namespace

namespace baa {
const BaaCallbacks& Callbacks() {
  return g_callbacks;
}
void* CallbackContext() {
  return g_ctx;
}

void EnsureStarted() {
  static bool done = false;
  if (done) {
    return;
  }
  done = true;
  InstallColorSchemeHook();
  InstallDialogHooks();
  InstallSwipeHook();
  InstallTargetUrlHook();
  InstallOpenPopupHook();
  // Once Chrome starts terminating, no new Browsers or tabs are made: Browsers
  // close through BrowserCloseManager (our windows' Close), and later calls from
  // the UI on a gone handle do nothing.
  static base::NoDestructor<base::CallbackListSubscription> on_terminating(
      browser_shutdown::AddAppTerminatingCallback(
          base::BindOnce([] {
        g_terminating = true;
        // The registrar must be gone before local state is.
        PinRegistrar().RemoveAll();
        CloseBareTabsForQuit();
      })));
  // The post-install dialog dereferences a null BrowserView when it closes
  // (extension_install_ui_desktop.cc); the install prompt itself still shows.
  static base::NoDestructor<base::AutoReset<bool>> no_install_ui(
      ExtensionInstallUI::disable_ui_for_tests(true));
  // Keeps Chrome's "last used profile" on Default: it follows whichever Space
  // was active, and a deleted Space's directory would be recreated by the next
  // start-up.
  PrefService* local_state = g_browser_process->local_state();
  auto reset = [](PrefService* local_state) {
    if (local_state->GetString(prefs::kProfileLastUsed) != chrome::kInitialProfile) {
      local_state->SetString(prefs::kProfileLastUsed, chrome::kInitialProfile);
    }
  };
  PinRegistrar().Init(local_state);
  PinRegistrar().Add(prefs::kProfileLastUsed, base::BindRepeating(reset, local_state));
  reset(local_state);
  InstallContextMenuHook();
  InstallPipHook();
  InstallAppModalFactory();
}

int RunChrome() {
  // Process-wide, and meant for embedders (WebView, Cast): without it
  // RenderFrameHost::ExecuteJavaScript CHECKs outside WebUI. baa_tab_eval needs it.
  content::RenderFrameHost::AllowInjectingJavaScript();
  // Before Chrome's main: every Browser Chrome makes gets a baa::Window.
  g_baa_create_browser_window = &Window::Create;
  g_exit_code = ChromeMainWith(*g_argv);
  return g_exit_code;
}
}  // namespace baa

int baa_abi_version(void) {
  return BAA_ABI_VERSION;
}

void baa_install_app(int argc,
                     const char** argv,
                     const BaaCallbacks* callbacks,
                     void* ctx) {
  // Every callback is called unguarded.
#define REQUIRE(f) CHECK(callbacks->f) << "BaaCallbacks." #f " is NULL"
  REQUIRE(key);
  REQUIRE(tab_created);
  REQUIRE(tab_state);
  REQUIRE(tab_favicon);
  REQUIRE(dialog);
  REQUIRE(tab_closed);
  REQUIRE(permission);
  REQUIRE(request_closed);
  REQUIRE(context_menu);
  REQUIRE(download);
  REQUIRE(resized);
  REQUIRE(devtools_dock);
  REQUIRE(fullscreen);
  REQUIRE(exclusive_access);
  REQUIRE(find_result);
  REQUIRE(tab_group);
  REQUIRE(autocomplete);
  REQUIRE(clear_done);
  REQUIRE(load_unpacked_done);
  REQUIRE(cdp);
  REQUIRE(media);
  REQUIRE(focus_requested);
  REQUIRE(swipe);
  REQUIRE(signed_in);
  REQUIRE(extensions_changed);
  REQUIRE(target_url);
  REQUIRE(extension_action);
  REQUIRE(extension_popup_opened);
#undef REQUIRE
  g_argv = new std::vector<const char*>(argv, argv + argc);
  g_callbacks = *callbacks;
  g_ctx = ctx;
  baa::InstallPlatformApp(*g_argv);
}

bool baa_is_quitting(void) {
  return g_terminating || browser_shutdown::IsTryingToQuit() ||
         browser_shutdown::HasShutdownStarted();
}

int baa_exit_code(void) {
  return g_exit_code;
}

bool baa_is_default_browser(void) {
  return shell_integration::GetDefaultBrowser() == shell_integration::IS_DEFAULT;
}

void baa_set_default_browser(void) {
  shell_integration::SetAsDefaultBrowser();
}

