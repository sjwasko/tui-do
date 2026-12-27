# tui-do — scripted demo recording, the one at the top of the README.
#
#   vhs docs/demo/tui-do-agent.tape
#
# The right-hand pane runs a *simulated* agent session (docs/demo/agent-demo.sh, installed
# as `agent`). There is no model behind it: the prose is fixed and only the `tui-do add` is
# real. Run seed-demo.py first; the keys below depend on its tasks.
#
# Records against the *demo* profile: a dev-instance account holding synthetic data
# only, and its own store. Neither the real store nor real task data is reachable from
# here, which is the point -- a screenshot of a real backlog publishes it permanently.
#
# The script is committed so the recording can be regenerated when the interface
# changes. A GIF cannot tell you it has gone stale; a tape re-run can.

Output docs/demo/tui-do-agent.gif

Set Shell bash
# JetBrainsMono Nerd Font, because VHS's default lacks the glyphs the interface uses:
# the ellipsis on a truncated title and the sync spinner both came out as underscores,
# which reads as a rendering bug in tui-do rather than a missing font.
Set FontFamily "JetBrainsMono Nerd Font"
Set FontSize 15
# The interface hides its sidebar below about 110 columns, so the pane it lives in has to
# be wider than that. Measured rather than calculated, twice, because the arithmetic was
# wrong both times: 1800px is 173 columns at this font size, a 30% shell pane leaves the
# interface 121, and the sidebar renders. 1440 gave it 93 and the sidebar was simply
# absent -- which is why `z s` looked like it did nothing.
Set Width 1800
Set Height 810
Set Padding 18
# tui-do's own dark page (BLUE_DARK in theme.rs) around both panes, so the shell sits on
# the same background as the interface.
Set Theme { "name": "tui-do dark", "background": "#11141B", "foreground": "#C9D1E0", "black": "#11141B", "red": "#FF6B6B", "green": "#63B07A", "yellow": "#E5C736", "blue": "#7AA2F7", "magenta": "#D2689C", "cyan": "#2DD5B7", "white": "#C9D1E0", "brightBlack": "#6B7690", "brightRed": "#FF8F8F", "brightGreen": "#7CC792", "brightYellow": "#F7E8B2", "brightBlue": "#A5C0FA", "brightMagenta": "#E08BB4", "brightCyan": "#8CD3CB", "brightWhite": "#FFFFFF", "selection": "#2A3550", "cursor": "#7AA2F7" }
Set TypingSpeed 60ms

# Two panes: the interface on the left, a shell on the right, so a task written from the
# command line can be seen arriving in the interface without cutting away.
#
# The panes deliberately use *different* stores. The right-hand shell writes to the server
# and the left-hand interface pulls it back with `r`, which is what actually happens when a
# second machine or an agent files something -- and it keeps two processes off one SQLite
# file.
Hide
# Panes get their environment from tmux itself rather than from typed exports, so nothing
# has to be cleared off screen afterwards.
Type "export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8"  Enter
# `tmux -u` forces UTF-8 output. Without it tmux decides from the locale, and VHS's
# shell does not inherit one -- so every non-ASCII character the interface draws came
# out as an underscore: the ellipsis on a truncated title, the sync spinner, all of it.
# It reads as a bug in tui-do and is not one. The font was never the problem; the same
# glyphs render correctly outside tmux.
Type "tmux kill-session -t demo 2>/dev/null; tmux -u new-session -d -s demo -e TUI_DO_CONFIG=$HOME/.config/tui-do/demo.yaml -e TUI_DO_DB=$HOME/.local/share/tui-do/demo.db"  Enter
Type "tmux set -g status off"  Enter
Type "tmux split-window -h -t demo -l 30% -e TUI_DO_CONFIG=$HOME/.config/tui-do/demo.yaml -e TUI_DO_DB=/tmp/tui-do-agent.db"  Enter
# `-L` rather than a pane index: tmux may be configured with base-index 1, and hardcoding
# 0.0 put the interface in the narrow pane on the first take.
Type "tmux select-pane -t demo -L"  Enter
Type "clear"  Enter
Type "tmux -u attach -t demo"  Enter

# Every new interactive shell runs the login greeting, which on this desktop prints the
# hostname, the LAN address and the tailnet address. That is not going in a public GIF.
# Both panes are cleared here, after the greeting has finished drawing -- the first take
# cleared too early and filmed all of it. This whole block is inside Hide, so none of it
# is captured either way.
Sleep 3s
Type "clear"  Enter
Sleep 500ms
Ctrl+b
Type "o"
Sleep 500ms
Type "clear"  Enter
Sleep 500ms
Ctrl+b
Type "o"
Sleep 700ms
# A plain prompt in both panes, so the recording machine is not named, and tui-do's own
# dark mode, which it remembers: `z t` steps from the terminal's colors to light to dark.
Type "PS1='$ '; clear"  Enter
Ctrl+b
Type "o"
Sleep 300ms
Type "PS1='$ '; clear"  Enter
Ctrl+b
Type "o"
Sleep 300ms
Type "tui-do"  Enter
Sleep 3s
Type "zt"
Sleep 300ms
Type "zt"
Sleep 500ms
Type "q"
Sleep 700ms
Type "clear"  Enter
Sleep 500ms
Show

Type "tui-do"  Sleep 500ms  Enter

# Let the first sync land before anything is filmed.
Sleep 4s

# --- the list ---------------------------------------------------------------
Down@400ms 4
Sleep 800ms
Up@400ms 2
Sleep 800ms

# --- open the details, widen them, then give them the whole window ------------
Enter
Sleep 1500ms
Type@350ms ">>>>"
Sleep 1500ms
Type "zz"
Sleep 2s
Type "zz"
Sleep 800ms
Type "z="
Sleep 700ms

# --- comments -----------------------------------------------------------------
Type "c"
Sleep 1800ms
Type@55ms "Looks good to me. Merging today."
Sleep 700ms
Enter
Sleep 1500ms
Escape
Sleep 900ms
Escape
Sleep 500ms

# --- quick-add: one line sets project, label, priority and a date -----------
Type "n"
Sleep 700ms
Type@60ms "Draft the quarterly summary +Work *urgent !4 friday"
Sleep 1500ms
Enter
Sleep 2s

# --- the Agents project ------------------------------------------------------
Type "gp"
Sleep 900ms
Type@120ms "Agents"
Sleep 700ms
Enter
Sleep 2s

# --- a task filed from the shell, arriving in the interface ------------------
Ctrl+b
Type "o"
Sleep 1200ms
Type@75ms "agent"
Sleep 900ms
Enter
# The script paces itself and takes about seven seconds.
Sleep 9s

Ctrl+b
Type "o"
Sleep 1200ms
# `r` pulls what changed. The new task appears without the interface being restarted.
Type "r"
Sleep 4s

# --- what is due soon, from every project -------------------------------------
# Two tabs, not one: focus cycles list -> preview -> sidebar.
Tab
Sleep 300ms
Tab
Sleep 500ms
Type "gg"
Sleep 300ms
Down
Sleep 500ms
Enter
Sleep 2500ms

# --- another color set, then light mode ---------------------------------------
Type "zc"
Sleep 2s
Type "zt"
Sleep 150ms
Type "zt"
Sleep 3s

Hide
Type "q"
Sleep 500ms
Type "tmux kill-session -t demo"  Enter
