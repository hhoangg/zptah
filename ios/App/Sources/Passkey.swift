import AuthenticationServices
import UIKit

/// Passkey sign-in with the same RP ID and Worker routes as the PWA (`/api/auth/login/options` and `/verify`).
/// iOS only lets an app use passkeys of a domain that lists the app in its apple-app-site-association file
/// (Associated Domains, a paid Apple Developer Program feature): see ios/README.md.
final class PasskeySignIn: NSObject, ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
    private var continuation: CheckedContinuation<ASAuthorizationPlatformPublicKeyCredentialAssertion, Error>?

    struct Failure: LocalizedError {
        let errorDescription: String?
        var cancelled = false
    }

    @MainActor
    func signIn(api: WorkerAPI) async throws {
        let (challengeId, options) = try await api.loginOptions()
        guard let challenge = (options["challenge"] as? String).flatMap(Base64URL.decode) else {
            throw Failure(errorDescription: "The server sent no challenge")
        }
        let rpId = options["rpId"] as? String ?? URL(string: api.baseURL)?.host ?? ""
        let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: rpId)
        let request = provider.createCredentialAssertionRequest(challenge: challenge)
        request.userVerificationPreference = .required
        if let allowed = options["allowCredentials"] as? [[String: Any]] {
            request.allowedCredentials = allowed.compactMap { ($0["id"] as? String).flatMap(Base64URL.decode) }.map {
                ASAuthorizationPlatformPublicKeyCredentialDescriptor(credentialID: $0)
            }
        }
        let assertion = try await perform(request)
        let credentialId = Base64URL.encode(assertion.credentialID)
        var response: [String: Any] = [
            "clientDataJSON": Base64URL.encode(assertion.rawClientDataJSON),
            "authenticatorData": Base64URL.encode(assertion.rawAuthenticatorData),
            "signature": Base64URL.encode(assertion.signature),
        ]
        if let user = assertion.userID, !user.isEmpty { response["userHandle"] = Base64URL.encode(user) }
        let credential: [String: Any] = [
            "id": credentialId,
            "rawId": credentialId,
            "type": "public-key",
            "response": response,
            "clientExtensionResults": [String: Any](),
            "authenticatorAttachment": "platform",
        ]
        _ = try await api.loginVerify(challengeId: challengeId, credential: credential)
    }

    @MainActor
    private func perform(_ request: ASAuthorizationRequest) async throws -> ASAuthorizationPlatformPublicKeyCredentialAssertion {
        try await withCheckedThrowingContinuation { continuation in
            self.continuation = continuation
            let controller = ASAuthorizationController(authorizationRequests: [request])
            controller.delegate = self
            controller.presentationContextProvider = self
            controller.performRequests()
        }
    }

    func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization authorization: ASAuthorization) {
        do {
            if let assertion = authorization.credential as? ASAuthorizationPlatformPublicKeyCredentialAssertion {
                continuation?.resume(returning: assertion)
            } else {
                continuation?.resume(throwing: Failure(errorDescription: "Unexpected credential type"))
            }
            continuation = nil
        }
    }

    func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
        do {
            let ns = error as NSError
            let message: String
            let cancelled = ns.domain == ASAuthorizationError.errorDomain && ns.code == ASAuthorizationError.canceled.rawValue
            if cancelled {
                message = "Sign-in was cancelled"
            } else if ns.domain == ASAuthorizationError.errorDomain, ns.code == 1004 || ns.code == ASAuthorizationError.failed.rawValue {
                message = "This build cannot use passkeys for this domain (Associated Domains is missing). See README: Passkeys."
            } else {
                message = error.localizedDescription
            }
            continuation?.resume(throwing: Failure(errorDescription: message, cancelled: cancelled))
            continuation = nil
        }
    }

    func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
        UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first ?? ASPresentationAnchor()
    }
}
