import Foundation

/// nilk-solana-mwa on iOS: Solana Mobile Wallet Adapter is Android-only,
/// so every call fails with `unsupported` (Rust reads that as "not
/// available"). Solana wallets on iOS are reached through WalletConnect
/// instead: the crate's `SolanaWallet`, with the `walletconnect` feature.
final class NilkSolanaMwaPlugin: NilkPlugin {
    let channel = "nilk.solana_mwa"

    func onCall(_ call: NilkCall) {
        call.error("unsupported", "Solana Mobile Wallet Adapter is only available on Android")
    }
}
