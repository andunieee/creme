# Sourced by the Linux packaging scripts. Sets the package name, application id, display name and
# Cargo feature flags for a network flavor. Usage: source packaging/linux/flavor.sh mainnet
network="${1:-testnet}"
case "$network" in
    mainnet)
        package=creme
        app_id=dev.creme.wallet
        display="Crème"
        features=(--no-default-features --features mainnet)
        ;;
    testnet)
        package=creme-testnet
        app_id=dev.creme.wallet.testnet
        display="Crème Testnet"
        features=(--features testnet)
        ;;
    *)
        echo "network must be mainnet or testnet, not \"$network\"" >&2
        exit 1
        ;;
esac
