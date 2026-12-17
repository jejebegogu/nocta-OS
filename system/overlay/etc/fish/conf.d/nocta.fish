# Nocta: Syntaxfarben und Prompt für fish (Werte aus design/tokens.toml).
# Systemweite Vorgabe; eigene Einstellungen in ~/.config/fish/config.fish haben Vorrang,
# weil wir nur globale (nicht universelle) Variablen setzen.

status is-interactive; or return

set -g fish_greeting ""

# Syntaxhervorhebung beim Tippen
set -g fish_color_normal F2F4F8
set -g fish_color_command 7C8CFF --bold          # accent: Befehle
set -g fish_color_keyword B48CFF                 # if, for, function …
set -g fish_color_param F2F4F8
set -g fish_color_option 5AB4F0                  # info: --optionen
set -g fish_color_quote 4CC38A                   # success: Zeichenketten
set -g fish_color_redirection F2B84B             # warning: > | &
set -g fish_color_end F2B84B
set -g fish_color_operator 5AB4F0
set -g fish_color_escape B48CFF
set -g fish_color_comment 6E7685 --italics       # text-tertiary
set -g fish_color_error F06A6A --bold            # danger: unbekannter Befehl
set -g fish_color_autosuggestion 4A505C          # text-disabled: Vorschläge
set -g fish_color_valid_path --underline
set -g fish_color_cwd 7C8CFF
set -g fish_color_user 4CC38A
set -g fish_color_host A9B0BE
set -g fish_color_search_match --background=2E3566
set -g fish_color_selection --background=2E3566
set -g fish_pager_color_prefix 7C8CFF --bold
set -g fish_pager_color_completion F2F4F8
set -g fish_pager_color_description 6E7685
set -g fish_pager_color_selected_background --background=1D212B

function fish_prompt
    set -l last $status
    set_color $fish_color_user; printf '%s' $USER
    set_color 6E7685; printf '@'
    set_color $fish_color_host; printf '%s ' (prompt_hostname)
    set_color $fish_color_cwd; printf '%s' (prompt_pwd)
    if test $last -ne 0
        set_color F06A6A; printf ' [%s]' $last
    end
    set_color 7C8CFF --bold; printf ' ❯ '
    set_color normal
end
