import AuthenticationServices

/// nilk-mcp OAuth on iOS: ASWebAuthenticationSession opens the authorization
/// URL in the system browser and delivers the redirect URL to the callback
/// when the user completes or cancels sign-in.
///
/// ASWebAuthenticationSession registers the redirect scheme internally — no
/// URL-scheme entry in Info.plist is needed. The user sees an "… wants to
/// sign in" confirmation prompt before the browser opens.
///
/// The access token is never logged or included in any error message.
final class NilkMcpAuthPlugin: NSObject, NilkPlugin, ASWebAuthenticationPresentationContextProviding {
    let channel = "nilk.mcp_auth"
    private var host: NilkPluginHost?
    private var session: ASWebAuthenticationSession?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        guard call.method == "open_for_code" else {
            return call.error("unimplemented", "nilk.mcp_auth has no \(call.method)")
        }
        guard session == nil else {
            return call.error("busy", "an OAuth session is already in progress")
        }
        guard let urlString = call.arg("url") as? String,
              let url = URL(string: urlString) else {
            return call.error("invalid_url", "not a valid URL")
        }
        let scheme = call.arg("redirect_scheme") as? String ?? ""

        let s = ASWebAuthenticationSession(
            url: url,
            callbackURLScheme: scheme
        ) { [weak self] callbackURL, error in
            self?.session = nil
            if let url = callbackURL {
                call.success(url.absoluteString)
            } else if let err = error as? ASWebAuthenticationSessionError,
                      err.code == .canceledLogin {
                call.error("cancelled", "the user cancelled sign-in")
            } else {
                call.error("failed", error?.localizedDescription ?? "unknown error")
            }
        }
        s.presentationContextProvider = self
        s.prefersEphemeralWebBrowserSession = false
        session = s
        s.start()
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        host?.viewController.view.window ?? UIWindow()
    }
}
