# shellcheck shell=sh
# Texte in Skripten auf Deutsch oder Englisch, gleiche Regel wie nocta-i18n (D-158). Einbinden:
#   . "${0%/*}/../lib/nocta/i18n.sh"
#   t "deutscher Text" "english text"
nocta_german() {
    for nocta_l in "${NOCTA_LANG:-}" "${LC_ALL:-}" "${LC_MESSAGES:-}" "${LANG:-}" \
        "$(sed -n 's/^LANG="\{0,1\}\([^"]*\).*/\1/p' /etc/default/locale 2>/dev/null)"; do
        case "$nocta_l" in
            '' | C | C.* | POSIX) ;;
            de*) return 0 ;;
            *) return 1 ;;
        esac
    done
    return 0
}
if nocta_german; then
    t() { printf '%s\n' "$1"; }
else
    t() { printf '%s\n' "$2"; }
fi
