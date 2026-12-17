# Nach dem Anmelden auf tty1 die grafische Nocta-Sitzung starten.
# Abschalten: NOCTA_NO_SESSION=1 setzen oder auf einem anderen TTY anmelden (Strg+Alt+F2).
if status is-login; and test (tty 2>/dev/null) = /dev/tty1; and not set -q WAYLAND_DISPLAY; and not set -q NOCTA_NO_SESSION
    exec nocta-session
end
