# Nocta: Syntaxfarben und Prompt für fish (Werte aus design/tokens.toml).
# Systemweite Vorgabe; eigene Einstellungen in ~/.config/fish/config.fish haben Vorrang,
# weil wir nur globale (nicht universelle) Variablen setzen.

status is-interactive; or return

set -g fish_greeting ""

# Syntaxhervorhebung beim Tippen
set -g fish_color_normal F4FBFA
set -g fish_color_command 5EE8D2 --bold          # accent: Befehle
set -g fish_color_keyword D4A5FF                 # if, for, function …
set -g fish_color_param F4FBFA
set -g fish_color_option 8CCBF2                  # info: --optionen
set -g fish_color_quote 8AF0E0                   # success: Zeichenketten
set -g fish_color_redirection FFD866             # warning: > | &
set -g fish_color_end FFD866
set -g fish_color_operator 8CCBF2
set -g fish_color_escape D4A5FF
set -g fish_color_comment 8FA4A9 --italics       # text-tertiary
set -g fish_color_error FF9A80 --bold            # danger: unbekannter Befehl
set -g fish_color_autosuggestion 5F7378          # text-disabled: Vorschläge
set -g fish_color_valid_path --underline
set -g fish_color_cwd 5EE8D2
set -g fish_color_user 8AF0E0
set -g fish_color_host BCCDD0
set -g fish_color_search_match --background=2A6E66
set -g fish_color_selection --background=2A6E66
set -g fish_pager_color_prefix 5EE8D2 --bold
set -g fish_pager_color_completion F4FBFA
set -g fish_pager_color_description 8FA4A9
set -g fish_pager_color_selected_background --background=24343F

function fish_prompt
    set -l last $status
    set_color $fish_color_user; printf '%s' $USER
    set_color 8FA4A9; printf '@'
    set_color $fish_color_host; printf '%s ' (prompt_hostname)
    set_color $fish_color_cwd; printf '%s' (prompt_pwd)
    if test $last -ne 0
        set_color FF9A80; printf ' [%s]' $last
    end
    set_color 5EE8D2 --bold; printf ' ❯ '
    set_color normal
end
