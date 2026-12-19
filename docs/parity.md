# Parity registry

One row per user-visible feature of Telegram Desktop, built from the areas in
`tdesktop/Telegram/SourceFiles/AGENTS.md` and the files in each area's
directories (tdesktop at the commit in `tdesktop/`, TDLib 1.8.69). This registry
is the definition of done: oxigram is finished when every row is `done`, or
`not applicable` with a reason.

- Milestones: M1 sign-in, M2 chat list, M3 history, M4 sending, M5 media,
  M6 profile and settings, M7 OS integration, M8 polish and delivery, M9 secret
  chats and topics, M10 bots, M11 stories, M12 calls, M13 payments, Premium and
  the rest, M14 parity sweep.
- Status: `todo`, `in progress`, `done`, `not applicable`.
- Verified: how the row was checked on a live account (or why it could not be).
  A row is `done` only after it ran in the real app on a live account;
  snapshots, fixtures and unit tests alone leave it `in progress`.
  Historical notes reflect the test setup and feature scope at the time.
- Every row was checked against `td_api.tl`: unless a row says otherwise, TDLib
  exposes what it needs.

## Sign-in (`intro/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| intro | Welcome screen with "Start Messaging" | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Offer to continue in the system language on the welcome screen | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Phone number entry with country picker, search and per-country format mask | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in; country list needs TDLib online |
| intro | Country preselected from the network (`getCountryCode`) | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | QR code login: show code, refresh on expiry, finish when accepted elsewhere | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Code sent to the Telegram app, with the "code sent to your app" hint | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Code by SMS, by phone call, flash call and missed call | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Code from Fragment, with the link to fragment.com | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Resend code with countdown and next delivery method | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Auto-submit when the code reaches its length; "wrong code" error | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Login email setup when the server requires one, and email code entry | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Reset the login email when the code does not arrive | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Cloud password (2FA) check with hint | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Password recovery through the recovery email code | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Account reset when the password is forgotten (with waiting period) | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Sign-up: first name, last name, photo | M1 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live sign-in |
| intro | Terms of service on sign-up and later updates of the terms | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | FLOOD_WAIT error (tdesktop shows the static `lng_flood_error`, no countdown) | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Clear errors: invalid phone, banned number box, too many attempts, network | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Stay signed in across restarts | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | Log out with confirmation | M1 | in progress | not verified: no API credentials yet, so no live sign-in |
| intro | The "alternatives to logging out" box (settings, passcode, add account) | M6 | todo | needs the settings sections it links to |
| intro | Sign in with a passkey | M7 | todo | |
| intro | Firebase code delivery | — | not applicable | Android/iOS-only delivery (`authenticationCodeTypeFirebaseAndroid/Ios`) |

## Accounts (`main/`, tray accounts menu)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| accounts | Add another account (up to 3, 6 with Premium) | M8 | in progress | snapshots 251-271 (`cargo run -p oxigram --example snapshots`): "Add Account" opens the QR intro, back returns, past the limit the limit box; one TDLib client and data directory (`account-N/`) per account; a second sign-in of the same user logs out and shows the existing one; limit box without the Premium bubble; not verified live yet |
| accounts | Switch accounts from the main menu, with unread badges per account | M8 | in progress | snapshots 251-271: the accounts list under the cover's arrow, ring on the active one, badges on the others, the arrow's and menu button's unread dot, right-click menu (copy phone, use this account, mark all read, log out); switching without a restart, the active one remembered; no arrow animation, no "Open in new window"; not verified live yet |
| accounts | Online while the window is active and in use, offline when it is not, after 30 s without a key press, click or wheel, or when the account is switched away (`Updates::updateOnline`, `offlineIdleTimeout`) | M8 | in progress | `features/presence.rs`; live 2026-11-04 (live test 30): "online" with the window in front, "last seen just now" behind it; the `OXIGRAM_LOG=features=debug` log shows Offline 31 s after the last input and Online again on a wheel turn; the timeout is the 30 s default, not the server's; mouse moves and the OS idle time (`LastUserInputTime`) do not count; offline on account switch not seen live (live test 27) |
| accounts | Accounts in the tray menu | M8 | todo | |
| accounts | Per-account notifications from inactive accounts | M8 | in progress | One notification controller per live account. Only the active account with a visible, focused window can suppress an open-chat banner. Native multi-account delivery is not yet verified. |
| accounts | Reorder accounts | M8 | todo | |

## Chat list (`dialogs/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| dialogs | Virtualized chat list in the server's order | M2 | done | live 2026-10-28 on the owner's account; snapshots (`cargo run -p oxigram --example snapshots`) |
| dialogs | Pointer cursor over chat and channel rows | M8 | in progress | The clickable row wrapper now shows a pointer. The macOS workspace checks passed. Pointer appearance still needs live verification. |
| dialogs | Row: userpic, name, time, last message with sender and entities | M2 | in progress | live 2026-10-28: rows right, but photo userpics were blurry and square; fixed (cut to a circle at the device size); live 2026-11-03 (oxigram.app): still very blurry after a restart. Cause: TDLib embeds the photo's file, already on disk from an earlier run, in the chat and user objects and sends no `updateFile` for it; the model kept only its id, so rows showed the 40 px minithumbnail forever. Fixed: `Photo` keeps the small (160 px) and big (640 px) files and the store learns them (unit test `a_userpic_downloaded_before_is_known_without_update_file`); snapshot 209 before/after, 1.7/255 mean difference from tdesktop's scaling of the same photo at 46 px ×2; not yet seen live; snapshots (`cargo run -p oxigram --example snapshots`); 2026-11-06 owner report: some userpics still blurry. Cause: the one-shot `downloadFile` stopped short and nothing asked again, so the minithumbnail stayed. Fixed: the store downloads userpics synchronously and asks again twice with 2 s and 4 s pauses (unit test `a_userpic_is_tried_three_times_with_growing_pauses`); the chat list, contacts, recipients, who-reacted and history userpics go through it; not yet seen live |
| dialogs | Row: media thumbnails and emoji in the last-message preview | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account; custom emoji draw as their fallback emoji until M5 |
| dialogs | Row: verified, Premium, emoji status, scam, fake and bot badges | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account; emoji status shows the Premium star until custom emoji land in M5 |
| dialogs | Row: unread counter (muted in grey), mention and reaction badges | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account |
| dialogs | Row: outgoing message read checks | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account |
| dialogs | Row: draft preview ("Draft:") | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account |
| dialogs | Row: typing, uploading and other chat actions | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account; one sender, no animated dots yet |
| dialogs | Row: online indicator on user userpics | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account |
| dialogs | Row: animated (video) userpics | M5 | todo | |
| dialogs | Row: mute icon, pinned icon, unread mark | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account |
| dialogs | Pinned chats: pin, unpin, drag to reorder, pinned limit box | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); pin and unpin from the context menu, drag onto another pinned row (target lights up, rows do not slide); limit box not built; not verified: no API credentials yet, so no live account |
| dialogs | Archive: collapsed row, open, archive and unarchive chats | M2 | in progress | live 2026-10-28: the archive row opens and collapses; archiving and unarchiving not tried (they change the account); snapshots (`cargo run -p oxigram --example snapshots`) |
| dialogs | Archive row collapse/expand and hide into main menu | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); collapse, expand, move to main menu and back, mark archive read; the collapsed bar does not scroll with the list; the "moved to the main menu" toast (snapshot 26); not verified: no API credentials yet, so no live account |
| dialogs | Live updates: new messages, edits, deletes, read states reorder the list | M2 | done | live 2026-10-28 on the owner's account; unit tests on the update fold |
| dialogs | Connecting / Updating / Waiting for network status with proxy state | M2 | in progress | live 2026-10-28: Connecting and Waiting for network around Wi-Fi off and on; status pill from M1; proxy state comes with M6 |
| dialogs | Adaptive one, two and three column layout with column resize | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); two columns with the edge drag (ratio saved in settings.json) and one column under 640 px (unit test, no snapshot); the third column comes with the info panel; not verified: no API credentials yet, so no live account |
| dialogs | Narrow (userpics only) chat list mode | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); drag the edge under 130 px; no search button and no folder sidebar in narrow mode yet; not verified: no API credentials yet, so no live account |
| dialogs | Chat context menu: pin, mute, mark read/unread, archive, add to folder | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account; mute has no duration submenu; add to folder not built |
| dialogs | Chat context menu: clear history, delete and leave, block, report | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); not verified: no API credentials yet, so no live account; report not built; destructive items confirm first |
| dialogs | Open chat in a separate window | M8 | todo | |
| dialogs | Chat preview without opening (peek) | M2 | todo | |
| dialogs | Touchpad swipe actions on rows (archive, read, pin, mute, delete) | M8 | todo | |
| dialogs | Swipe back from the Archive or a folder | M8 | in progress | Offline macOS snapshots show the back arrow during a right swipe and a return to All Chats from both lists. Physical trackpad input remains unverified. |
| dialogs | Search: chats, contacts and global results | M2 | done | live 2026-10-28 on the owner's account; snapshots (`cargo run -p oxigram --example snapshots`) |
| dialogs | Search: messages across all chats with date and type filters | M2 | in progress | message results with paging; the found-messages bar opens tdesktop's filter menu (From archive, All / Private / Groups / Channels) mapped to `searchMessages`; unit tests only, as the snapshot run has no TDLib replies; tdesktop's global search has no date filter (min/max date 0), the calendar jump comes with search in one chat; not verified: no API credentials yet, so no live account |
| dialogs | Search: in one chat, by sender | M2 | todo | |
| dialogs | Search: hashtags and cashtags, in this chat or everywhere | M2 | in progress | everywhere: `#tag` and `$TAG` queries go through the message search; recently searched hashtags (ranked as `incrementRecentHashtag`, saved in settings.json) show over the results while a hashtag is typed, checked by eye with seeded data (snapshot windows cannot type); picking one completes the query, the cross forgets it (not exercised: needs hover in an active window); in this chat waits for search in one chat (M3); public posts by hashtag are M13; not verified: no API credentials yet, so no live account |
| dialogs | Search: public posts in channels (with Premium limits) | M13 | todo | |
| dialogs | Search: recent searches and top peers strip | M2 | in progress | while the search field is focused: frequent contacts strip (`getTopChats`) with online dots and counters, Recent list (`searchRecentlyFoundChats`) with Clear, Remove from Recent and Clear all; chats picked from search results join Recent; checked by eye with seeded data in a throwaway run, since snapshot windows never become active and gpui sends no focus events there; no "Show more" grid, no Hide frequent contacts; not verified: no API credentials yet, so no live account |
| dialogs | Search: channel and app suggestions in the empty search | M2 | in progress | Chats / Channels / Apps tabs over the suggestions: channels you joined (folds to 5 with Show more), similar channels (`getRecommendedChats`), apps you use (`getTopChats` web-app bots); checked by eye with seeded data in a throwaway run; TDLib 1.8.69 has no popular apps list, no Join button yet, no posts / media / downloads tabs; not verified: no API credentials yet, so no live account |
| dialogs | Search: Saved Messages tags | M3 | in progress | unit tests (`cargo test -p model saved_tags`, `cargo test -p features search_tags`); snapshot 73: searching in Saved Messages without Premium shows the lock pill "Add tags" and "to your Saved Messages" with the arrow, which open what tags are; with Premium the tags (`getSavedMessagesTags`) show as pills with their names and counts, unused ones hidden, and picking one searches by it (`searchSavedMessages`) with or without text, checked by eye once with a fixture answer; not verified: no API credentials, so no live tags; one tag at a time (TDLib's search takes one); the list is loaded once per search; no right-click menu to rename a tag; the pill's right end has no arrow point; custom emoji tags show a star; the Premium box is a plain box until M13 |
| dialogs | Top bar suggestions: set a userpic, set a birthday, contacts' birthdays | M6 | todo | |
| dialogs | Top bar suggestions: unreviewed login, Premium offers and grace period | M13 | todo | |
| dialogs | Top bar suggestions: low Stars for subscriptions, gift auctions, custom promo | M13 | todo | |
| dialogs | Proxy sponsor (promoted) chat at the top | M6 | todo | |
| dialogs | Communities in the chat list, with joinable and requested chats | M6 | todo | |
| dialogs | Forum rows with the latest topics | M9 | todo | |
| dialogs | Stories strip above the list and story rings on userpics | M11 | todo | |
| dialogs | Offer to restore separate windows after restart | M8 | todo | |
| dialogs | Contacts list with online status, search and sorting | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); sorted by last online, name search; no alphabet toggle, section headers or Add contact button; not verified: no API credentials yet, so no live account |
| dialogs | Empty-state screens (no chats, empty folder, no results) | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); loading, no chats, empty folder and no search results texts; no Add contact / Edit folder links yet; not verified: no API credentials yet, so no live account |

## Chat folders (`boxes/filters/`, folder tabs)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| folders | Folder tabs on top or in a left sidebar, with unread counts | M2 | done | live 2026-10-28 on the owner's account; snapshots (`cargo run -p oxigram --example snapshots`); the left sidebar by default when the window is 452 px or wider (snapshots 11, 16-18, 38-40: icons from TDLib's icon names, names up to three lines, badges, the main menu button, the folder menu, drag to reorder), tabs on top otherwise or with the tabs-on-top setting (snapshots 20-37), counters grey when all unread chats are muted; the switch is "Tabs view" in Settings > Folders (snapshot 328); no Edit button under the folders |
| folders | "All chats" tab and its position | M2 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`); "All" always first; TDLib's main_chat_list_position ignored; not verified: no API credentials yet, so no live account |
| folders | Folder tab context menu: edit, mark as read, add chats, delete | M2 | in progress | snapshots 32-36: Mark as read (asks past 1000 unread), Remove with tdesktop's confirmation (delete wording for folders with invite links), All chats' Mark all chats as read; Edit folder, Edit folders and Add chats wait for the folder editor (M6); the shared-folder leave-chats box is missing; not verified: no API credentials yet, so no live account |
| folders | Reorder folders by dragging tabs | M2 | in progress | snapshot 37 (the dragged tab follows the pointer); dropping on a folder tab sends `reorderChatFolders`; "All chats" stays first (moving it is Premium, M13); the other tabs do not slide aside; not verified: no API credentials yet, so no live account |
| folders | Folder editor: name with emoji, icon, included and excluded chat types and chats | M6 | in progress | unit tests (`cargo test -p model chat_folders`, `-p features folder_chats_box`); snapshots 329-330: "New Folder" / "Edit Folder" from Settings > Folders with the name (12 characters), "Add Chats" and "Add Chats to Exclude" opening the type and chat chooser (ticks on the userpics), the chosen types and chats listed with a cross; Create or Save checks the name, an empty folder (`lng_filters_empty`) and an "All chats" copy (`lng_filters_default`), then sends `createChatFolder` / `editChatFolder`, keeping the icon, color and custom emoji TDLib had; no icon picker, tag color, emoji in the name, default name from the types, search in the chooser or chat limit box; not opened from the tab menu yet; not verified live |
| folders | Folder color and folder tags on chat rows (Premium) | M13 | todo | |
| folders | Recommended folders | M6 | in progress | Settings > Folders lists `getRecommendedChatFolders` with their descriptions and an "Add" button that creates the folder; a suggestion whose name an existing folder has is hidden; not verified live (snapshots have no TDLib) |
| folders | Shareable folder links: create, edit, delete, join from a link | M6 | todo | |
| folders | Add a chat to a folder from the context menu or by drag and drop | M6 | todo | |
| folders | Folder limit box | M6 | todo | |

## Chat screen (`history/`, top bars)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| history | Title bar: name, status (online, last seen, members, subscribers), typing | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42-43); not verified: no API credentials yet, so no live history; buttons, one-column back arrow not snapshotted |
| history | Title bar buttons: search, call, video call, info panel, menu | M3 | in progress | snapshots 50/51 and 62-63 (`cargo run -p oxigram --example snapshots`); search and the menu toggle; not verified: no API credentials, so no live chat; calls come with M12, the info panel with M6 |
| history | Chat menu: mute, clear history, delete, report, auto-delete, wallpaper | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 50/51); not verified: no API credentials, so no live actions; mute (for good), clear history, delete or leave with the chat list's confirmations; no report, auto-delete or wallpaper yet |
| history | Bubbles with tails, grouping by sender and time, userpics in groups | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42-43); not verified: no API credentials yet, so no live history; no wide-window mode |
| history | Sender names in peer colors, admin and member titles | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42-43); not verified: no API credentials yet, so no live history; no admin and member titles; 2026-11-06 owner report: channel posts had no channel name. Now channel posts show the channel's name in its color without a userpic (`hasFromName`, `displayFromPhoto`), groups keep names and userpics (snapshot 64) |
| history | Date separators, sticky date on scroll | M3 | in progress | snapshots 42-43 and 59 (`cargo run -p oxigram --example snapshots`); scrolling up floats the top message's day over the history for 1 s, scrolling down only on entering another day (3 s), 200 ms fades, hidden while the message's own badge is in place, a click opens the calendar; not verified: no API credentials yet, so no live history; the next day's badge slides under the floating one instead of pushing it up |
| history | Unread messages separator and jump to first unread | M3 | in progress | Offline snapshots 42/44/45 cover opening and navigation. The read-inbox snapshots show the separator and chat count clearing on a simulated read without scrolling. Live delivery remains unverified. Only visible rows in the active window are reported with `viewMessages` (not with `Views::Withhold`), which also makes TDLib refresh their views and reactions |
| history | Service messages for every action type | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; common actions only, others hidden |
| history | Outgoing state: clock, sent, read, failed with retry | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42-43); not verified: no API credentials yet, so no live history; failed shows the clock, no retry |
| history | Edited mark, channel views, forwards count, post signatures | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; no forwards count yet |
| history | Forwarded header (user, channel, hidden sender, saved from) | M3 | in progress | Known users open their profile. Chats and channels open the source conversation and show its avatar when available. Hidden senders show Telegram’s localized notice without a link. Origin mapping is covered offline. Saved-from links and live navigation remain open. |
| history | Open a group sender profile from their name or avatar | M3 | done | Signed-in macOS verification on 2026-11-21 opened the intended profiles from a group message author name and another author’s avatar. |
| history | Reply header with quote, jump to replied message and back | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/44/45); not verified: no API credentials, so no live chat; replied messages fetched with getMessage; click jumps, the down button returns, the target is shaded |
| history | Reply to a message in another chat, reply to a story | M3 | in progress | unit test (origin name and caption-less media, story poster); snapshot only (54); not verified: no API credentials, so no live chat; the header names the origin in its color with the quote or media kind, a story reply names the poster and "Story"; no peer emoji or thumbnail, clicking does not open the other chat or the story yet |
| history | Swipe to reply and to go back | M8 | in progress | Offline macOS snapshots show a left swipe opening the original row’s reply in the composer and a right swipe leaving the chat. Unit tests cover vertical scrolling, mouse wheels, cancellation, reversal and momentum. Physical trackpad input remains unverified.  Held gestures show the reply cue and moving message or the edge arrow. Cancellation clears the reply cue. |
| history | "via @bot" label | M3 | in progress | snapshot 42 and unit test (`cargo test -p features via_names`); "via @username" after the sender's name in the service color, alone when no name shows; not verified: no API credentials, so no live inline-bot message; dropped on forwarded messages (tdesktop appends it to the forward line), a click does not insert the bot's username into the message field yet (M4) |
| history | Entities: bold, italic, underline, strikethrough, code, pre | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; underline, strikethrough and pre not in the fixtures |
| history | Entities: syntax highlighting in pre blocks with copy button | M3 | in progress | snapshot only (64-68); header band with the language and the copy icon, click copies with tdesktop's toast; syntax highlighting blocked: tdesktop's highlighter (lib_spellcheck/libprisma) is not in the read-only checkout; not verified live (no API credentials) |
| history | Entities: links, text links, mentions, hashtags, cashtags, bot commands | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; links, text links (confirm box), mentions, hashtags open; cashtags and bot commands are inert |
| history | Entities: emails, phone numbers, bank cards with their menus | M3 | in progress | unit test (`cargo test -p features phone_numbers_and_bank_cards`); snapshots 67/68: a phone opens "Copy Phone Number" over who has the number ("This number is not on Telegram" in the runner); emails open mail and copy from the message menu; bank cards open "Copy Card Number" with the bank's links and name from `getBankCardInfo`; not verified: no API credentials, so no live lookups; no "Add to contacts" (M6); the found user opens their chat, not the profile (M6); menus open once TDLib answers instead of showing "Loading..." |
| history | Entities: spoilers with the reveal animation | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; click reveals, no particle animation |
| history | Entities: block quotes and expandable quotes | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 42/43); not verified: no API credentials, so no live chat; expandable quotes do not collapse |
| history | Entities: custom emoji in text | M5 | in progress | Custom emoji use the fallback glyph’s text layout and render the downloaded still or a TGS frame over it. Captions use the same path. One to three custom emoji can draw large. Clicking opens the pack, and Power Usage can stop TGS playback. Inline WebM animation, reply snippets, the chat list and live verification remain open. |
| history | Entities: formatted dates and timestamps (timecodes) | M3 | in progress | unit tests (`cargo test -p features dates`: relative and absolute formats, entities moved around the new text); snapshots 64-66: "6:30 pm" sent with a time-only format reads "18:30" as a link and opens "Copy Date"; not verified: no API credentials; relative dates refresh with the history, not on a timer; captions keep dates as sent (M5); 24-hour times for every locale (M7); no "Add to Calendar" (M7) or "Set a Reminder" (M4); timecodes wait for media players (M5) |
| history | Large single emoji and animated emoji | M5 | in progress | unit test (`cargo test -p features large_emoji`: one to three known emoji alone, skin tones, selectors restored); snapshot 181: one to three emoji at 36 px with no bubble, the time on its pill beside them (over their corner when sent); an animated emoji plays its TGS once at 112 px in the Lottie player (ADR 0007), with its skin tone (`fitzpatrick_type`), and again on a click; Power Usage's "Animated emoji" off shows its first frame; a lone emoji TDLib sent without its sticker asks `getAnimatedEmoji` and plays Telegram's; custom emoji alone show big and loop; not verified live; no partner interaction effects (`emojiInteraction`), no sound; emoji under a name, reply or forward stay in a bubble; a selected message does not tint them |
| history | Emoji interactions (click an animated emoji, see the partner's) | M5 | todo | |
| history | Link previews: small or large media, above or below the text | M3 | in progress | TDLib media is rendered as a small thumbnail or large preview in the supplied position. A signed-in macOS run verified the narrow-width overflow fix. The remaining layouts still need live coverage. |
| history | Keep link-preview images inside narrow chat bubbles | M3 | done | Signed-in macOS verification on 2026-11-21 confirmed the image stayed inside the bubble at the width that originally reproduced the overflow. |
| history | Loading history upward and downward without scroll jumps | M3 | in progress | unit tests (model history, list splices); `scripts/history-perf.sh`: adding 50 older messages near the top of a 10,000-message history changes no history pixel (3 runs); not verified live: no API credentials yet, and loading newer pages is not measured |
| history | Scroll-to-bottom button with unread counter | M3 | in progress | Snapshots 44/45 cover the scroll control. The align-private scenario toggles the mention counter without reserving a gutter for the controls. Live verification remains open. |
| history | Jump buttons to unread mentions and unread reactions | M3 | in progress | snapshots 42 and 44 (stacked over the down button with their counters); not verified: no API credentials, so searchChatMessages with the unread filters and viewMessages never ran live; a click jumps to the oldest of the newest 100 and reads it at once instead of when it scrolls into view; no show/hide animation |
| history | Jump to a date with the calendar | M3 | in progress | snapshots 55/56 and unit tests (`cargo test -p features calendar`); a date badge opens the month with the badge's day highlighted, days before the chat's first loaded day or after today disabled, a click jumps to the day's first message (getChatMessageByDate, then the message after it); not verified: no API credentials, so the jump never ran live; one month at a time with arrows instead of tdesktop's scrolling months, weeks start on Monday, no month/year chooser, no selecting days to clear history |
| history | Highlight of the message jumped to | M3 | in progress | snapshot only (44, 52, 53); shaded with the selection overlay for 3 s after a reply or pin jump, no fade yet; jumped-to message lands at the top, not centered |
| history | Text selection and copy within and across messages | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 46/47); not verified: no API credentials, so no live chat; copying to the clipboard not checked by eye; drag selects within one message, across messages selects messages as tdesktop does; no double-click word selection or autoscroll while dragging |
| history | Keyboard text selection | M8 | todo | |
| history | Multi-message selection: forward, delete, copy, download | M3 | in progress | snapshot only (`cargo run -p oxigram --example snapshots`, 46/47); not verified: no API credentials, so no live chat; copying to the clipboard not checked by eye; drag or Ctrl/Cmd+click selects, Ctrl/Cmd+C copies, Escape and Cancel clear; the selection bar's Forward N (snapshots 104-105) and Delete N (asks TDLib, then the delete box); download comes with M5; delete through the menu (not verified live) |
| history | Message context menu with all actions for the message type | M3 | in progress | unit tests (item choice per selection and permissions, revoke checkbox); snapshot only (`cargo run -p oxigram --example snapshots`, 48/49); not verified: no API credentials, so no live permissions, message links or deletes; copy text and links, copy message link, delete with "delete for everyone", select and select up to here; reply, edit (plain text only), forward and forward selected (M4, not verified live); no pin or report yet; the menu snaps to the window instead of opening upward |
| history | Read date of outgoing messages ("read at") and who-read in small groups | M3 | in progress | unit tests (`cargo test -p features read_date`); in a private chat the menu of one outgoing message starts with "today at 14:05" (getMessageReadDate when getMessageProperties allows it), or "read" when either side hides read dates; not verified: no API credentials, so never seen live or in a snapshot; in a group the line names the one viewer, says "3 Seen" or "Nobody Viewed" (getMessageViewers when `can_get_viewers`; unit test `cargo test -p features seen_names`); the line is inert (no "show when" link to privacy settings), and has no viewer userpics or submenu listing the viewers |
| history | Pinned message bar with multiple pins, cycling and unpin | M3 | in progress | snapshot (42, 52, 53) and unit tests (`cargo test -p features pinned`, `-p model pins`); not verified: no API credentials, so searchChatMessages, updateMessageIsPinned and unpinning were never run live; first 100 pins only; hiding when the user can't unpin lasts until restart; with several pins the close button gives way to "show all" (snapshot 53) |
| history | Pinned messages section | M3 | in progress | snapshots 60-61 and unit test (`cargo test -p model pins`); the bar's "show all" opens the chat's pins under "2 pinned messages" with a back arrow (Escape also goes back), over "Unpin all N messages" with a confirmation (unpinAllChatMessages) or "Don't show pinned messages" for those who may not pin; not verified: no API credentials, so unpinning all never ran live and pin rights never came back true; the chat reopens at its newest message instead of where it was, no down button or search inside the section, a message click does not jump to it in the chat |
| history | Contact status bar: add contact, block, report spam, share phone | M3 | in progress | unit tests (`cargo test -p model action_bar`, `cargo test -p features contact_status`); snapshots 69-71: "ADD CONTACT" and "BLOCK USER" under the top bar with the close button, Block asks with tdesktop's text and an outside click cancels; the bar follows TDLib's chatActionBar: add or block, unarchive or block, unarchive or report, report spam and leave, share my phone number (asks with the user's own number), the join-request note that opens "Response to your join request"; not verified: no API credentials, so no live bar or actions; Add adds under their current name without EditContactBox (M6); Block's box has no report or delete checkboxes; no narrow-window icons, emoji status notice or bot photo offer |
| history | Business bot bar and paid-message bar | M13 | todo | |
| history | Join requests bar for admins | M6 | todo | |
| history | Translate bar and translated messages | M13 | todo | |
| history | Group call / video chat bar | M12 | todo | |
| history | Channel post comments (discussion) and the replies section | M3 | in progress | unit tests (thread history takes only its own new messages, post over replies, unread comments); snapshot only (64: the button under posts, "Leave a comment" and "12 comments" with the last three commenters and the unread dot); the replies section checked once with a temporary fixture thread (bar "2 comments", the post, "Discussion started", the replies; Back restores the channel pixel for pixel), not kept as a snapshot because the snapshot run has no TDLib answers; not verified: no API credentials, so no live discussion group; no compose in the thread (M4), no "N replies" in groups, the count in the bar is as of opening, opens at the newest reply instead of the first unread; 2026-11-06 owner report: the comments bar sat outside and offset under photo posts; it now sits inside the photo's bubble with the text padding (snapshot 64, the photo post) |
| history | Saved Messages: sublists per origin chat and tags | M6 | in progress | the model keeps a history per Saved Messages topic (`getSavedMessagesTopicHistory`); tdesktop lists the sublists in the Saved Messages profile (`Info::Saved::SublistsWidget`), so the list waits for the profile panel (M6) |
| history | Sponsored messages in channels with "about" and hide | M3 | in progress | unit test (`cargo test -p model sponsored`: text ads keep their details, media ads are skipped); checked once with a temporary fixture ad, since the snapshot run has no TDLib answers: the "Ad" box after the last post with "what's this?", the title, the text and the button, the hide and menu pill beside it; the menu (advertiser info, About These Ads, Report Ad, Hide), the about box, and Hide's "No Ads" box for non-Premium users; not verified: no API credentials, so getChatSponsoredMessages, clickChatSponsoredMessage, viewMessages and reporting never ran live; text ads only (media ads with M5); one ad after the last post, none between posts; no bots' top-bar ads; the Premium preview box (M13) is a plain box; report options open as a menu; seen once the item is in view, not when its text's bottom is |
| history | Protected content (no forwards, no copy, no screenshots) | M3 | in progress | unit test (`cargo test -p features protected_messages`); messages TDLib marks as not saveable offer no Copy in the menu, and Ctrl+C over them copies nothing and shows "Copying is not allowed…" for the chat's kind; not verified: no API credentials, so no live protected chat; forwarding is not built yet (M4), screenshots are the M7 platform row |
| history | "Pull to next channel" at the bottom of a read channel | M3 | in progress | unit tests (`cargo test -p features pull_next`); snapshots 75-76: scrolling on past the end of a channel grows the capsule with the arrow and the next channel's userpic, past 96 px shows its userpic, unread count and name (or a check and "You have no unread channels"), and letting go (trackpad lift or a 250 ms pause) opens it; the stages were checked by eye with a longer pause; the next channel is the first unread channel in the main list, then folders, then the archive; not verified: no API credentials, so not on a live account, and the trackpad lift is not exercised (snapshots send single wheel events); 2026-11-06 owner report: switching was too easy. Now only a scroll that starts after a 250 ms pause begins a pull (a running fling does not), and the pull moves at half the scroll (unit test `only_a_scroll_after_a_pause_begins_a_gesture`); the card grows in over 150 ms and the indicator slides away over 200 ms after letting go (`ui::anim`, frames only while running, off with Interface animations); no bounce; no "Pull up" / "Release" hint over the compose area until the compose bar (M4); the open folder does not come first; the Chat Settings checkbox turns it off (snapshot 327); forum topics are not pulled through |
| history | Swipe back gesture | M8 | todo | |
| history | Unsupported message notice | M3 | in progress | snapshot 54 and a unit test (`cargo test -p features unsupported`); tdesktop's italic notice with its link, in the bubble and the chat list preview; not verified live (no API credentials) |
| history | Bot "about" card in an empty bot chat and start button | M10 | todo | |
| history | Sensitive (18+) media blurred, with the show setting | M5 | todo | |
| history | Message effects on send (Premium) | M13 | todo | |
| history | AI summary of long messages and threads | M13 | todo | |
| history | Streamed (live-typed) bot replies | M10 | todo | |
| history | Ephemeral (self-hiding) messages | M9 | todo | |

## Reactions (`history/view/reactions/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| reactions | Reaction counters in bubbles with userpics in small chats | M3 | in progress | unit tests (order: paid, then most chosen by others; userpics only when all who reacted are named and at most 3; both sides in private chats; the emoji look for lone code points); snapshot 64: counts with the chosen one filled, userpics, the time on the last row or wrapped below; 2026-11-06 owner report: live channel posts showed no reactions. Cause: TDLib reloads a message's reactions only for messages passed to `viewMessages`, which oxigram never sent for the messages in view; fixed (see the unread row), not yet seen live. Custom emoji reactions draw their sticker's picture (`getCustomEmojiStickers`), a star until it lands; an album shows its first message's reactions as tdesktop does; clicking a chip adds or takes back the user's reaction (`addMessageReaction`, `removeMessageReaction`); not verified: no live reaction sent yet (only in Saved Messages per the account rules); the paid reaction shows a plain star and its chip sends nothing (Stars, M13); Saved Messages tags draw as plain pills without titles 2026-11-09: a right click on a chip in a group opens who reacted on that reaction's tab (`ShowWhoReactedMenu`, as the reactions box rather than a menu); not seen live. |
| reactions | Hover button, reaction strip and expanded selector with custom emoji | M4 | in progress | Live macOS checks showed all available reactions on a channel post and scrolling in a group. The strip now fits small sets without an expand button. Eight or more choices open the scrollable grid. The dedicated hover button, hover animation and advanced effects remain open. |
| reactions | Quick reaction on double-click | M4 | in progress | unit test (`the_quick_reaction_is_the_heart_when_offered_else_the_first`); a double click on a message's row (not its text, not while selecting) toggles ❤ when the message takes it, else its first available reaction; not verified live; the account's own default reaction (`updateDefaultReactionType`, settings row "default reaction") is not read yet |
| reactions | Reaction animations | M8 | in progress | Reaction chips use Telegram’s static artwork when loaded. Adding plays the center and around effects while Power Usage allows it. Removing cancels the flight. Re-adding restarts the retained frames at frame zero. The Lottie clock is covered offline. Large effects, strip-to-chip flight, the generic custom-emoji effect and live verification remain open. |
| reactions | Who reacted list with tabs per reaction | M3 | in progress | unit tests (the menu line's text rules from `refreshText`, tab order, the reaction type sent to TDLib); checked once by a temporary fixture: "63 Reactions" in a channel post's menu, the list with All 63 / 🔥48 / 👍12 / 😍3 tabs and rows with the reaction; not verified: no API credentials, so no live `getMessageAddedReactions`; the list is a layer, not the info column (M6); no tab of who only saw the message; no userpics or submenu in the menu line; rows and a single reactor do not open profiles (M6); custom emoji show a star placeholder (M5) |
| reactions | Paid star reactions with the top senders list | M13 | todo | |
| reactions | Allowed reactions per chat | M6 | todo | |

## Admin log (`history/admin_log/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| admin-log | Recent actions of a group or channel | M6 | todo | |
| admin-log | Filters by action type and admin | M6 | todo | |

## Compose and sending (`history/view/controls/`, `chat_helpers/`, sending boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| compose | Multi-line field with auto-grow and scroll | M4 | in progress | snapshots 77-84 and unit tests (`cargo test -p ui text_`); not verified live yet |
| compose | Send a text message, split past the length limit, the text kept when refused | M4 | in progress | unit tests (`cargo test -p model send`), snapshot 83 (a refused send gives the text back); not verified live yet |
| compose | Formatting by shortcuts and context menu (bold, italic, underline, strike, mono, spoiler, quote, link, clear) | M4 | todo | |
| compose | Markdown-style formatting while typing | M4 | todo | |
| compose | Send with Enter or Ctrl+Enter, by setting | M4 | in progress | unit tests (`cargo test -p ui submit`), snapshot 83 (Enter submits), snapshots 143-150 (the switch in the settings box, an open field follows it); not verified live yet |
| compose | Send menu: silent, scheduled, when online | M4 | in progress | snapshots 129-138: right click on send in the field and in the files box; Saved Messages offers only a reminder; not verified live yet |
| compose | Schedule box and scheduled messages section (edit, send now, reschedule) | M4 | in progress | snapshots 131-142: the box (day over the calendar, time, silent bell, send when online); the section from the button by the field, "Scheduled for" days, Send Now and Reschedule; no editing yet; not verified live yet |
| compose | Reply panel, reply with a quote, reply in another chat | M4 | in progress | snapshots 96-100 (Ctrl/Cmd+Up and Down, refused send keeps the reply); the panel and reply from the menu; no quote or reply in another chat yet |
| compose | Edit message panel, edit caption and media | M4 | in progress | snapshots 93-95 (Up in an empty field, Escape gives the field back); plain text only, no captions or media yet |
| compose | Forward panel with options: hide sender, hide captions, change recipient | M4 | in progress | snapshots 106-109 (panel, comment sent first, refused send keeps it); no options menu yet |
| compose | Share / forward box: several recipients, comment, search | M4 | in progress | snapshot 105 and unit test (`cargo test -p features recipients`): one recipient, local name search; no several recipients or global search yet |
| compose | Link preview panel: remove, above/below, larger/smaller media | M4 | todo | |
| compose | Cloud drafts per chat and per topic, synced | M4 | in progress | snapshot 69 (Ben's draft in the field); topic drafts saved, not loaded yet |
| compose | Draft stash (keep a draft aside and restore it) | M4 | todo | |
| compose | Mention autocomplete | M4 | todo | |
| compose | Hashtag autocomplete | M4 | todo | |
| compose | Bot command autocomplete | M10 | todo | |
| compose | Emoji suggestions by shortcode and keywords | M4 | todo | |
| compose | Sticker suggestions by emoji | M5 | todo | |
| compose | Character counter and limits for text and captions | M4 | todo | |
| compose | Emoji, sticker and GIF button with the tabbed panel | M5 | in progress | All three tabs were opened in the signed-in macOS test build. The picker stays open after a click, with category shortcuts and installed pack covers. Search and live sending across the picker tabs remain open. |
| compose | Attach: photos and videos (compressed or as files), files, albums | M4 | in progress | Picker, clipboard and drag-and-drop share the media/document choice. Oversized photos use temporary JPEGs in media mode. Video metadata and local transcoding remain open. |
| compose | Send files box: grouping, spoiler, caption above or below, reorder | M4 | in progress | snapshots 119-124: grouping, as documents, caption; no spoiler, caption above or reorder yet |
| compose | Paste images and files from the clipboard | M4 | in progress | unit-tested; not run live |
| compose | Drag and drop files into the chat (compressed or as files zones) | M4 | in progress | snapshots 119, 124 |
| compose | Upload progress and cancel | M4 | in progress | snapshot 118: still arc, size text, cancel deletes the pending message |
| compose | Send a GIF with a caption | M5 | todo | |
| compose | Voice recording: hold, lock, cancel, preview, view once | M4 | in progress | snapshots 125-128 from preset samples: hold, release in or outside the field, lock, Cancel; no preview, pause or view once yet |
| compose | Round video recording | M5 | in progress | Native macOS capture and optional FFmpeg capture elsewhere, adaptive mirrored preview, masked H.264/AAC MP4, cancellation and TDLib video note send. Offline tests cover native track timing and FFmpeg capture. Device and account checks pending. |
| compose | Send-as chooser (send as a channel) | M4 | todo | |
| compose | Slow mode countdown and send restrictions | M4 | todo | |
| compose | Join, mute/unmute, unblock and start-bot bars in place of the field | M4 | in progress | snapshots 85-89; `cargo test -p model rights` |
| compose | Search in chat bar with results navigation and sender filter | M3 | in progress | snapshots 62-63 and unit tests (`cargo test -p features chat_search`); the top bar's search button swaps the bar for a field after a back arrow (Escape or the arrow closes it); typing searches after 0.9 s, Enter at once (searchChatMessages); the bottom bar shows "1 of 12" or "No results" with the calendar and up/down arrows that jump to and shade each result, dimmed at the ends; the results bar was checked by eye once with a fixture answer, since the snapshot run has no TDLib; not verified: no API credentials, so no live search; first 100 results only (Saved Messages tags: see the dialogs search row), no sender filter, no results list, no F3/Ctrl+G stepping, no highlighting of the query in the text |
| compose | Delete messages: for me or for everyone, with confirmation | M4 | in progress | unit tests (`cargo test -p features delete`); snapshots 221-247: tdesktop's `DeleteMessagesBox` texts and checkbox per chat kind (private, basic group, channel, Saved Messages, selection), the hints; no "Remember this choice" (the owner's call); not verified live (live test 26) |
| compose | Report messages with reasons | M4 | todo | |
| compose | Pin message box (notify all members, pin for both) | M4 | todo | |
| compose | Create polls and quizzes (with media and links on options) | M4 | todo | |
| compose | Create and edit checklists, add and mark tasks | M4 | todo | |
| compose | Share a location and live location (location picker) | M5 | todo | |
| compose | Share a contact | M4 | todo | |
| compose | Send dice and other animated emoji games | M5 | todo | |
| compose | Auto-delete timer for new messages in a chat | M4 | todo | |
| compose | Spell checking in the field | M8 | todo | |
| compose | Compose with AI and AI tones | M13 | todo | |
| compose | Suggested posts to channels (with price and date) | M13 | todo | |
| compose | Paid messages to users and groups that charge Stars | M13 | todo | |
| compose | Rich messages: compose, edit, send | M13 | todo | |

## Media in messages (`history/view/media/`, `media/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| media | Photos with blurred placeholder and progressive load | M5 | in progress | unit tests (`cargo test -p features photo`: tdesktop's sizes); snapshots 151-153: sized from the dimensions into 430x430 (at least 200x100, taller when that crops under a quarter), the minithumbnail until the download completes, the caption below, the time on a dark pill over the picture without one, the bubble's corners on the picture, no bubble, shadow or tail behind a photo alone and a round corner where the tail would be (`needsBubble`, `skipBubbleTail`); not verified: no live photo yet; the minithumbnail is stretched, not blurred; no loading radial or cancel; a caption wider than the photo does not widen it; narrow and wide snapshots 153 confirm that the image scales with its caption; no click to open (the viewer row); a still of another shape than its box no longer stretches the bubble (gpui took the image's ratio) |
| media | Albums in mosaic layout | M5 | in progress | unit tests (`cargo test -p features grouped_layout album`: tdesktop's `LayoutMediaGroup` for two, three, four and more parts); snapshots 160-162: photos and videos of one album as one message in the mosaic, the other rows empty as tdesktop hides them, the caption of the one part that has one below, the bubble's corners only on the outer parts, no bubble behind an album without a caption or header; not verified: no live album yet; albums of files or music show as separate messages; narrow and wide snapshots 162 confirm proportional tile scaling; a part that arrives after the rest does not re-measure the row |
| media | Videos: thumbnail, duration, inline autoplay without sound | M5 | in progress | unit tests (`cargo test -p features video`); snapshots 157-159: TDLib's still (the minithumbnail until it loads) sized as a photo, a round button in the middle that downloads, cancels with the arc while it loads, then plays; "1:15, 8.3 MB", "3.0 / 12.0 MB" or the length on a pill top left; the caption below; not verified: no live video yet; it plays in the system player, not inline, and no autoplay (the media viewer row); a still arc; tdesktop sizes videos slightly differently from photos |
| media | Video covers and video timestamps | M5 | in progress | unit test (`cargo test -p features video`: the mark's place and the corner insets); snapshots 195-196: a video's `start_timestamp` as tdesktop's line along the bottom, the started part in the active color and the rest in the player's, square under a caption, inset at round corners; a sender's cover photo (`messageVideo.cover`) replaces TDLib's still and its minithumbnail; not verified: no live cover or timestamp yet; the line's ends are cut square, not rounded with the corners; the video does not start at the timestamp (no in-app player yet) |
| media | Streaming playback while downloading | M5 | in progress | unit tests (`cargo test -p media stream`: a range on disk reads at once, a missing range is asked for and waited on, a seek far ahead asks from there, reading asks a few seconds ahead and not the whole file, closing wakes a waiting read, a failed request and a download that stops short reach the reader instead of hanging, on a fake file source; `cargo test -p media video`: a file with its index at the end plays as it lands, dropping a waiting stream ends its thread); FFmpeg reads a TDLib file through custom I/O (`media::stream`, 64 KB buffer), asking `downloadFile` at priority 32 with an offset and a limit of 5 s of the file's rate and waking on `updateFile`; one decoder path for a path and a stream; live run 2026-11-06 (reading only, `OXIGRAM_SILENT=1`, `OXIGRAM_WITHHOLD_VIEWS=1`): a 113.8 MB channel video not in the cache plays from a click in 0.64 s and 1.76 s to the first frame (docs/perf.md), seeks to 1:02 of 1:04 and to the middle show their frame at once, the seek bar shows the part on disk past the playhead, it plays to the end without a stall; a reopen with the part in TDLib's cache starts in 0.11 s; a round video, a GIF and a voice message not on disk play from a click in their bubbles; not verified: tdesktop's time on the same video, the buffering spinner (the data never ran late on this connection), a song in the player bar, Save As after a full load; a streamed voice plays without the speed control; the received part counts from the reader, not every downloaded range |
| media | Files: icon, size, progress, download, open, show in folder | M5 | in progress | unit tests (`cargo test -p features file_row launch`); snapshots 154-156: the circle downloads, cancels with the arc while it loads, then opens; size or "x / y MB" beside the time; "Show in Finder" in the menu once on disk; opening asks first for executables, unknown types and files that can expose the IP address (tdesktop's lists), never for a verified user's files, and only reveals files without an extension; not verified: no live download yet; a still arc; no Save As, no "Don't ask again" per extension (M7), no thumbnails for image and video files, no music or voice layouts |
| media | Music files with the player | M5 | in progress | unit tests (`cargo test -p model a_song`: tdesktop's `FormatSongName`; `cargo test -p media audio`: streaming on the silent clock); snapshots 209-211: "Performer – Title" (or the title, or the file name) in a file row with the play circle; "3:45, 8.2 MB" until downloaded, the transfer while it loads, the length on disk, "0:01 / 0:08" while it plays; Play streams it through FFmpeg in the history's one audio slot, so a voice or another song stops it; MP3 and M4A voices stream the same way; not verified: no live song yet; no album cover, no seek bar in the row, the next song does not follow and the song plays on across chats in the player bar (row 301) |
| media | Voice messages: waveform, play, seek, speed | M5 | in progress | Pitch-preserving tempo in decoded voices and streamed audio including rounds. Offline tone and clock tests. Other unit tests (`cargo test -p media`: OGG Opus decodes back to its length, the output mixes and interpolates; `cargo test -p features waveform`: tdesktop's bar resampling; `cargo test -p model message`: the 5-bit waveform unpacks); snapshots 163-164: the waveform in tdesktop's bars and colors, an unheard incoming voice in the played color, the circle downloads, cancels with the arc, then plays; "0:07, 117.1 KB", "20 / 58 KB" or the length below with a dot until someone listened; playing marks it listened (not with `Views::Withhold`), "0:03 / 0:07" moves, the play button pauses, a click on the waveform seeks; not verified: no live voice played yet (no sound in automated runs); speed only in the player's code until the player bar (row 301), and it shifts the pitch; no drag or hover to seek; the next voice does not follow (row 304); MP3 and M4A voices open in the system player 2026-11-09: speed for voices and rounds (`features/src/speed.rs`, tdesktop's `voicePlaybackSpeed`): the player bar shows a voice with "Name, today at 11:00" and the speed button left of the cross; a click toggles 1x and the last faster speed (1.7x first), a right click opens the 0.5-2x presets; the audio output steps through frames at the speed (pitch moves with it); unit tests `speed`, `audio`; seen live 2026-11-10: a click turned 1X into 1.7X on a round and the 18 s round ended in about 11 s (silent run, nothing heard). |
| media | Voice and video transcription (Premium) | M13 | in progress | Voice and round video messages share a transcription button and context action. TDLib checks permissions on request. Partial and final text appear below the media. A refresh checks the final result and retries a temporary failure once. Scenario 175 covers a timeout followed by partial and final text. Live verification remains open. |
| media | Round video messages | M5 | in progress | snapshots 175-176: a 240 px circle without a bubble, the still and the middle button that downloads, cancels or plays; the length (or length and size) on the service pill bottom left with a dot until someone watched it, the time on the service pill bottom right; playing an incoming one marks it viewed (`openMessageContent`); snapshots 206-208: Play plays it in the circle (`history/inline_video.rs`) with the played part around the edge (`VideoMessageSeek` without the seek) and the time left on the pill, a click pauses and resumes, at the end the still comes back; with its sound; not verified: no live round video yet; a voice or another round does not pause it; no seek on the ring, no picture-in-picture when it scrolls away (it stops); no transcription (M13) 2026-11-09: no square bubble or sender name around a round or sticker in groups (tdesktop paints names only in bubbles), which read as a doubled round; a round plays as a voice in the global player (one sound at a time, the bar with speed); paused, the ring is `VideoMessageSeek`: a press in the 40 px band along the edge grabs the dot, a drag shows frames every 100 ms, the release seeks (unit tests `round_seek`); scrolled away it keeps playing in the float; seen live 2026-11-10: rounds in a private chat as single circles, the bar "Name – вчера в 14:50" with 1X, paused at 0:13 the ring with its dot, a drag to the bottom seeked to the middle frame. |
| media | Stickers: WebP, animated TGS (Lottie), video WebM | M5 | in progress | unit test (`cargo test -p features sticker`: `DownscaledSize` into the 224 px box); snapshots 173-174: a still sticker alone without a bubble at tdesktop's size, the time on the service pill over its corner; a TGS sticker loops in the Lottie player (ADR 0007) at its display size, one player per file and size shared by every message; a Premium sticker plays its effect once beside it (1.49× its size, past the edge away from the bubble's side, `kPremiumShift`); Power Usage's "Autoplay in chat" off shows the first frame; snapshots 206-208: a WebM sticker on disk loops muted over the chat with its alpha (libvpx's VP9 decoder for streams WebM marks with alpha, as tdesktop's `FindDecoder`; unit test `cargo test -p media webm`); not verified live; the still sticker in snapshot 174 does not draw (already so before the Lottie work); WebM stickers still show stills in the emoji panel and set boxes; edges are not premultiplied, so a sticker drawn larger than decoded can show a dark fringe; a reply or forward puts the sticker in a bubble instead of tdesktop's side pill; selection tints the sticker's square, not its shape; no click to open the set; frames of big stickers are rendered each time (no disk frame cache) |
| media | GIFs (MPEG-4 animations) with autoplay | M5 | in progress | snapshots 157-159: as videos, with "GIF, size" or "GIF" on the pill; snapshots 206-208: a GIF on disk plays muted and looped in its bubble while on screen (one decoder per GIF in view, stopped when it scrolls away), unless a spoiler hides it; a click pauses; not verified: no live GIF yet; a click does not open the viewer; the frame is stretched to the box, not cropped; no autoplay setting (row "Auto-download and autoplay settings") |
| media | Dice and slot machine animations | M5 | in progress | snapshot 181: a die plays its final sticker once at 112 px (Lottie), or shows its emoji big when TDLib gives none; not verified: no live dice yet; no throw animation before the result or win effect; a slot machine shows its emoji instead of its layered reels |
| media | Contacts in messages | M5 | in progress | unit tests (`cargo test -p features contact`: CRC-32 and the color of a card with no account, as `FakePeerIdForJustName`); snapshots 165-166: the card in a box tinted like a reply, the 42 px userpic, the name in the account's color and the formatted phone; MESSAGE opens the account's chat, ADD shows for someone not in contacts and adds them under the card's name; a card with no account has its initials and no buttons; not verified: no live card yet; no AddContactBox (M6), no VIEW CONTACT box for vCards, no ripple, no drag text |
| media | Locations, venues and live locations with a map preview | M5 | in progress | unit test (`cargo test -p model location`: points keep six decimals, the Maps link); snapshots 167-169: a 320x240 map with tdesktop's pin in the middle, the time on its pill; a venue's title and address under it in the link preview's fonts; the bubble's color until the picture loads; the map picture is TDLib's `getMapThumbnailFile` at zoom 14, scale 2; a click opens Apple Maps (Google Maps off macOS); not verified: no live map yet (the snapshots have no TDLib session, so no picture); a live location shows as a still point titled "Live Location", without the sender's pin, the updated line or the countdown; a failed map lookup stays blank until the chat reopens |
| media | Polls and quizzes: vote, retract, results, explanation | M5 | in progress | unit tests (`cargo test -p model poll`: option order, when results show; `cargo test -p features poll`: quiz marks, Retract vote and Stop poll in the menu); snapshots 177-179: tdesktop's question, kind line, radios or checks, Vote for several answers, percents, counts and bars, the quiz's red and green marks, the explanation, the total on the time's line; votes go through `setPollAnswer`, Stop poll through `stopPoll` after tdesktop's warning; not verified: no live poll yet; no custom emoji, option media, voters list, close timer or bulb toggle (the explanation always shows); a pending vote shows a still ring |
| media | Checklists in messages | M5 | in progress | unit test (`cargo test -p model checklist`: tasks keep who did them); snapshots 182-183: tdesktop's title, "Checklist" or "Group Checklist", a radio per task when the user may mark it, else a check or a dot in the file color, the completer's name under a done task, "1 of 3 completed" over the time; a click marks a task through `markChecklistTasksAsDone`; not verified: no live checklist yet; no completer's userpic beside the check, no fireworks, no adding tasks, no toast when marking is not allowed |
| media | Games | M10 | todo | |
| media | Invoices | M13 | todo | |
| media | Story mentions and shared stories | M11 | todo | |
| media | Gift, unique gift, Premium gift and giveaway service boxes | M13 | todo | |
| media | Suggested profile photo and birthday suggestion boxes | M6 | todo | |
| media | Media spoilers | M5 | in progress | unit test (`cargo test -p features spoiler`: the dots are placed the same way every frame); snapshots 170-172: a photo and a video under a spoiler show their preview with white dots, no play button, the time still on its pill; a click reveals that message; not verified: no live spoiler yet; the preview is stretched, not blurred, and the dots stand still (the particle animation comes with M8 polish, as for text spoilers); no reveal animation; each album part reveals on its own |
| media | Paid media (Stars) | M13 | todo | |
| media | View-once photos, videos and voice messages | M5 | in progress | unit test (`cargo test -p features service`: "Expired photo", "Expired video", "Voice message expired"); snapshots 189-194: a view-once photo under dots with tdesktop's fire in its circle and the "1" badge, a timed one with the fire alone; a click opens the view-once photo alone in the viewer (no paging, no save) and calls `openMessageContent` (skipped under `Views::Withhold`); expired media as service lines; not verified: no live run; covered videos do nothing on click (no in-app video player yet); no countdown ring or seconds label; view-once voice and round messages play inline without tdesktop's `TtlMediaLayerWidget`; no viewer badge or tooltip |
| media | Similar channels block after joining | M6 | todo | |
| media | Call messages (missed, outgoing, duration) | M12 | todo | |
| media | TON transfer messages | M13 | todo | |
| media | Theme documents in messages | M6 | todo | |
| media | "Save as" for files and media | M5 | in progress | unit test (`cargo test -p features save_as`: each kind's label); snapshot 156: "Save As..." under "Show in Finder" in a downloaded file's menu, also for photos, videos and voices; the save box opens in Downloads with the file's name (a photo's `photo_<date>.jpg`) and copies the file; protected chats get no item; not verified: no live save yet (the save box needs a person); only files already on disk, tdesktop downloads straight to the chosen path |
| media | Auto-download by chat type, media type and size | M6 | todo | |
| media | Download manager with the downloads list | M5 | in progress | unit test (`cargo test -p model downloads`); snapshots 197-199: a file's or video's download goes through TDLib's list (`addFileToDownloads`); the bar under the chat list with the ring, the name or "3 files", "x / y MB", then "View in chat" / "View in downloads"; a click on one file opens its message, on several the downloads section (snapshots 200-201: `searchFileDownloads` newest first in place of the chat, tdesktop's shared-files rows: the colored square with the extension, or the circle that resumes or cancels with the arc, the name, the size or "x / y MB", the date that opens the message; Escape or back closes it); the connecting pill moves above the bar; unit test `cargo test -p features downloads`; not verified: no live download yet; only the newest 100, no search, no delete, no pause (cancel instead), no right-click menu, no selection, no video thumbnails in the squares; a still ring without tdesktop's grow and fade; no thumbnail in the circle; voice notes download outside the list |

## Media viewer and player (`media/view/`, `media/player/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| media-view | Full-window viewer for photos and videos with paging | M5 | in progress | The viewer opens photos and videos, pages through loaded media and streams video while downloading. Offline macOS snapshots cover opening, paging and closing. Paging through media beyond the loaded history and signed-in coverage remain open. |
| media-view | Zoom, fit, rotate, fullscreen | M5 | in progress | unit tests: tdesktop's `zoomIn`/`zoomOut`/`zoomReset` levels and `countZoomFor` fit; a photo opens fitted when bigger than the window, else at a point per pixel; Cmd+=/-/0 and Cmd+wheel, drag to move; not verified: no live run; no rotate or fullscreen; zoom keeps the middle, not the mouse point |
| media-view | Album thumbnails strip | M5 | todo | |
| media-view | Caption, sender and date; forward, delete, save, copy | M5 | in progress | The viewer shows the sender, date and full caption in a scrollable panel below the media, with Save when permitted. Offline macOS renders reached the final line for photos and videos while keeping zoomed media clear of the panel. Forward, delete, copy and rich caption formatting remain open. |
| media-view | Trackpad media paging and pinch zoom | M8 | in progress | Phased input in the offline macOS snapshots paged from video to photo and zoomed the photo. Physical trackpad input remains unverified. |
| media-view | Video controls: play, seek, volume, speed, quality | M5 | in progress | unit tests (`cargo test -p media video`: an H.264 clip decodes scaled down and in order to its end, a seek drops what came before and starts at the target, a missing file fails on the thread, sizes shrink to fit; `cargo test -p features media_view`: a video starts at its start time); snapshots 202-205: Play on a downloaded video opens it in the viewer, frames from the FFmpeg decoder thread (VideoToolbox when it takes the stream) on the wall clock, tdesktop's 480x72 controller with play/pause, the played and left times and the seek bar (click and drag), Space plays and pauses; sound through `media::AudioPlayer` (FFmpeg decode and resample on a thread, half a second ahead of the output; unit tests `cargo test -p media audio` on the silent clock), paused and seeked with the picture; not verified: no live video yet; sound and picture keep separate clocks; no volume, speed, quality, fullscreen or PiP; the controller never hides; streams while downloading (row "Streaming playback while downloading") 2026-11-09: the speed button at the controller's top right (`videoPlaybackSpeed`, toggle on click, presets on a right click); not seen live. |
| media-view | Picture-in-picture | M5 | todo | |
| media-view | Profile photo gallery in the viewer | M6 | todo | |
| media-view | Text recognition in photos (select and copy) | M7 | todo | |
| media-view | Sponsored messages in long videos | M5 | todo | |
| player | Audio player bar with playlist panel | M5 | in progress | snapshot 211: while a song plays, tdesktop's 35 px bar above the chat column with the play/pause button, "Performer – Title" (performer semibold), the time played, the close cross and the 2 px played line; one global player (`features/src/player`), so the song plays on across chats and the history rows follow it; the line seeks on click, the cross stops; previous and next through the chat's songs in message order (unit test `the_next_song_is_newer_and_the_ends_stop`), the closed end dimmed, and a song that ends starts the next after downloading it; snapshot 212: resting on the bar's name opens the playlist panel after 300 ms (`features/src/player/panel.rs`), 344 px under the bar with the first circle under the pointer, kept in the window, the songs newest first with play or pause and the length ("played / length" for the one playing), scrolled to it, at most 280 px tall; a click plays or pauses a song; it closes 300 ms after the pointer leaves the name and the panel; the playlist becomes the chat's 32 songs around the one playing (`searchChatMessages` with the audio filter) once they arrive; not verified: no live song yet (the 32-song request only runs live); no month headers, download icon or progress in the panel, no fade; saved Repeat Off, One and All for songs, with offline wrap and EOF tests; Repeat All wraps within the loaded playlist; speed controls and a voice bar are implemented; saved song volume with mute/restore and five right-click presets; offline gain and silent-clock tests; saved Reverse and Shuffle within the loaded playlist; offline navigation and wrapping tests; a continuous volume slider remains open |
| player | Repeat, shuffle, reverse order, speed, volume | M5 | in progress | Offline tests cover order, repeat, persistence and gain. The song bar offers saved Reverse and Shuffle, speed presets, and mute or volume presets. Shuffle and Repeat All use the loaded playlist. Continuous volume slider and live inspection remain open. |
| player | Floating round-video player | M5 | in progress | 2026-11-09: a round that scrolls out of view plays on in a 128 px circle at the history's top right (`history/round_float.rs`) with the played arc; a click pauses, a double click jumps to the message; always the top right corner, no dragging to another corner or away to close; seen live 2026-11-10: the circle appeared top right when the playing round scrolled away. |
| player | Voice messages queue and listened marks | M5 | in progress | Previous, Next and natural completion follow the loaded voice notes in this conversation or topic. Queued incoming unlistened notes report through the receipt policy after playback moves. The offline navigation test confirms that song ordering and repeat do not affect the voice queue. Scoped TDLib search widens the queue beyond loaded history. Timed, view-once and unsent notes are excluded from automatic playback. A round may advance to a voice note at normal EOF. Round auto-start and live verification remain open. |
| player | OS media controls (macOS Now Playing, Windows SMTC, MPRIS) | M7 | todo | |

## Stickers, emoji and GIFs (`chat_helpers/`, sticker boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| stickers | Emoji panel: categories, recent, skin tones, search | M5 | in progress | snapshots 110-116 + unit tests (`emoji_panel`, style-gen `emoji`): recent and categories with footer; no skin tones or search yet |
| stickers | Custom emoji packs in the emoji panel (Premium) | M5 | in progress | Installed packs show stills and TGS animations. Premium selections carry their exact text ranges through edits in the compose field, splitting and failed-send restoration. A matching typed glyph stays plain. Search, draft synchronization, sent-message editing with custom emoji, inline WebM animations and live verification remain open. |
| stickers | Sticker panel: recent, favorites, installed sets, search, trending | M5 | in progress | Installed regular packs are grouped in the Stickers tab. Visible tiles load their artwork and hovered TGS stickers animate. Selecting sends the original file ID in the active topic, with the reply if present. The request is covered offline. Recents, favorites, search, trending, WebM tile playback and live verification remain open. |
| stickers | Jump to installed emoji and sticker packs from their cover shortcuts | M5 | in progress | macOS Computer Use verified both footers, opening a pack in each tab and paging to the next emoji covers. The pack shortcuts are implemented. |
| stickers | GIF panel: saved GIFs and search | M5 | in progress | Saved GIFs prefer the downloadable JPEG and use the minithumbnail while it loads. One hovered tile can play a muted preview. Sent animations loop in chat and retain the original file ID. Offline tests cover the send request, preview bounds and decoder restart for MP4 and GIF. GIF search and live verification remain open. |
| stickers | Sticker set box: preview, add, remove, share link | M5 | in progress | 2026-11-09: a click on a sticker in the history, or on a custom emoji in a text, opens its set (`history/sticker_set_box.rs`, `getStickerSet`): the title, five stickers a row (eight emoji), and "Add Stickers N", "Remove N stickers" or "Done" for official sets (`changeStickerSet`, never pressed live); animated stickers show their still, no share link or menu, no preview on hold, no Premium lock on emoji sets; not seen live. |
| stickers | Installed, archived and featured sets manager with reorder | M6 | todo | |
| stickers | Emoji picker overlay on hold (variants) | M5 | todo | |
| stickers | Emoji style sets (download and switch) | M6 | todo | |
| stickers | Sticker preview on hold | M5 | todo | |
| stickers | Create a sticker or sticker set | M13 | todo | |

## Info panel and profiles (`info/`, `profile/`, `boxes/peers/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| info | Info panel in the right column, as a layer or in a separate window | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28): opens as a layer from the chat's name and "My Profile", boxes over it go back to it; no third column or separate window |
| info | User profile: photo, name, status, bio, usernames, phone, birthday | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28): the big photo replaces the preview once downloaded, the bio edit saves (put back after); the birthday edit not tried; one username, the phone as +digits; one's own status follows oxigram's presence (row "Online while the window is active") |
| info | User profile: personal channel, notes, business hours and location | M6 | todo | |
| info | Profile action buttons: message, mute, call, video call, gift, share | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28) that the rows show, none pressed; Report is hidden on one's own supergroups and channels and in basic groups (`fillChannelActions`, fixed after the run, not checked live): Send Message, the notifications toggle, share contact, delete contact, block or unblock, report (TDLib's reasons and comment), delete or leave; no calls (M12) or gifts (M13); rows without tdesktop's info icons |
| info | Shared media tabs: photos, videos, files, music, voice, links, GIFs | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28): counts from `getChatMessageCount`, each list the newest 100 as preview rows; photos open the viewer and page through (videos not opened: no sound in checks), others the message; no thumbnail grid |
| info | Shared media calendar and zoomable grid | M6 | todo | |
| info | Common groups and similar channels | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); not verified live yet (live test 28): groups in common open their chat; no similar channels |
| info | Group and channel profile: description, link, members, admins | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28): description, invite link, recent members opening their profiles; no admins list |
| info | Members list with search, roles, kick and restrict | M6 | todo | |
| info | Bot profile: description, commands, privacy policy | M10 | todo | |
| info | Profile photo gallery, set, change and delete own photos | M6 | in progress | snapshots 281-296 (`cargo run -p oxigram --example snapshots`); verified live 2026-11-04 (live test 28) for the viewer; Set Photo not tried: the userpic opens a user's photos in the viewer, a group's current photo; Set Photo without the crop editor; no delete |
| info | Profile color, cover and emoji backgrounds | M13 | todo | |
| info | Emoji status picker | M13 | todo | |
| info | QR code for a profile or username | M6 | todo | |
| info | Profile stories tab and story albums | M11 | todo | |
| info | Gifts tab and gift collections | M13 | todo | |
| info | Profile music (saved music) | M13 | todo | |
| info | Polls list in a chat | M6 | todo | |
| info | Short info card on userpic hover/click | M6 | todo | |
| info | Birthday effect on profiles | M8 | todo | |
| info | Create an avatar from emoji or sticker | M6 | todo | |
| peers | Edit contact: name, share phone, delete contact, add contact | M6 | todo | |
| peers | Block and unblock users; blocked list | M6 | todo | |
| peers | Report a chat or user with reasons | M6 | todo | |
| peers | Create a group (members, title, photo, auto-delete) | M6 | in progress | snapshots 301-307 (`cargo run -p oxigram --example snapshots`): name and photo, Enter or Next, contacts picked (picked rows keep the hover background, no round checks or chips), Create makes a basic group and opens it; no auto-delete choice; verified live 2026-11-04 (live test 29) with no members and no photo (the account has no contacts: TDLib's `getContacts` returned 0), deleted from its profile |
| peers | Create a channel (title, photo, description, type) | M6 | in progress | snapshots 308-312: name, photo, description, Create; then Public with a t.me link or Private with the invite link, Save or Skip, then subscribers; owners delete it from its profile (tdesktop: the Edit box); the link is not checked as it is typed (a refused one marks the field); the public/private step needs TDLib, so it has no snapshot; verified live 2026-11-04 (live test 29): Private with its invite link, Save, the subscribers box, the channel opens, Delete channel confirmed; Public, the photo and the subscribers' Skip (added after the run) not tried live |
| peers | Add members, invite by link | M6 | todo | |
| peers | Edit group or channel: title, photo, description | M6 | todo | |
| peers | Group and channel type: public with usernames (reorder, collectible) or private | M6 | todo | |
| peers | History visibility for new members, discussion group link, signatures | M6 | todo | |
| peers | Permissions, slow mode, banned rights per member | M6 | todo | |
| peers | Admins with rights and custom titles | M6 | todo | |
| peers | Allowed reactions | M6 | todo | |
| peers | Invite links: create, edit (expiry, limit, approval, subscription), revoke | M6 | todo | |
| peers | Join requests: approve, dismiss | M6 | todo | |
| peers | Transfer ownership | M6 | todo | |
| peers | Channel and group colors and levels | M13 | todo | |
| peers | Member tags | M6 | todo | |
| peers | Communities: create, manage, add chats, pending requests | M6 | todo | |
| peers | Enable topics in a group | M9 | todo | |
| peers | Verify peers (verification bots) | M10 | todo | |
| peers | Replace boosts between chats | M13 | todo | |

## Settings (`settings/`, settings boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| settings | Main page with account card, sections and settings search | M6 | in progress | snapshots 145, 313-315: the layer with back, search, menu (Add Account, Edit info, Log Out) and close, the cover (photo opens the photo viewer, username copies the link or asks for one), the sections in tdesktop's order with the language label, Premium and help groups; search by title and keywords, recent searches; shortcuts: the Premium stars are flat, no Stars balance or TON row, no keys legend button, Battery and Animations, Language, Ask a Question and Send a Gift do nothing yet, the sections open empty until built; FAQ and Features open in the browser; not verified live yet |
| settings | Settings search with keyboard navigation | M6 | todo | no arrow keys, no FAQ articles from the FAQ page |
| settings | Own profile QR code: card, copy and share the link | M6 | in progress | snapshot 317: the code of `getUserLink` with the username under it, copy and share (the recipients box) pass the link; shortcuts: no colour themes, emoji or gift patterns, no countdown for a contact link, copy gives the link, not the card's image; not verified live yet |
| settings | My account: name, username, bio, birthday, phone number change | M6 | in progress | snapshot 320 and unit test (`cargo test -p features username`): Edit info opens it; the photo (opens your photos) with the camera button (pick a photo), name and status, the bio saved a second after typing with the characters left, name, phone (tdesktop's "change it in the mobile app" box), username (its box checks the name as you type: bad symbols, too short, then Telegram's `checkChatUsername`), birthday; shortcuts: no right-click copy menus, no name colour row, no accounts list, no crop editor for the photo, the birthday is typed as day.month.year; not verified live yet |
| settings | Personal channel | M6 | in progress | snapshot 320 (the row): the box lists `getSuitablePersonalChats`, a click sets it (`setPersonalChat`), Remove takes it off, with tdesktop's toasts; Remove sits beside Done; not verified live yet |
| settings | Notifications: private chats, groups, channels, stories, reactions | M6 | in progress | Settings > Notifications and Sounds, snapshot 321: private chats, groups and channels rows with tdesktop's split toggle, which mutes or unmutes the default through TDLib (`setScopeNotificationSettings`; chats on the default follow it), and the details line with the exceptions count (`getChatNotificationSettingsExceptions`); "Contact joined Telegram" through TDLib's option. Not verified live (live test 33). Missing: clicking a row opens nothing instead of the type page (sound, exceptions list), no stories or reactions rows |
| settings | Notifications: sound, preview, sender, count badge, include muted | M6 | in progress | The switches are there and persist in settings.json (desktop, Dock bounce, sound, name, text, pinned messages, include muted, count unread) but change nothing yet: oxigram has no desktop notifications, sounds or Dock badge (M7). No preview card, volume slider, calls or system integration groups, or "include muted in folder counters" |
| settings | Notification exceptions per chat | M6 | todo | |
| settings | Custom notification sounds (upload, choose, per chat) | M6 | todo | |
| settings | Privacy: phone number, last seen (with read-time hiding), profile photo | M6 | in progress | Settings > Privacy and Security (snapshots 322-323): each row shows TDLib's rule (`getUserPrivacySettingRules`) as tdesktop labels it, with the -/+ exception counts; the box has the three options, the warning, the exceptions and saves with `setUserPrivacySettingRules`. Not verified live (live test 34). Missing: last seen's read-time switch and one-time confirmation, phone number's "who can find me by number", profile photo's public photo |
| settings | Privacy: forwards, calls, voice messages, invites, birthday, gifts, bio | M6 | in progress | Same box as the row above, plus saved music. Not verified live. Missing: forwards' sample message, calls' peer-to-peer part, Premium rows (voices, gifts' mini apps) |
| settings | Privacy: messages from non-contacts (Premium or Stars price) | M13 | in progress | Privacy and Security > Messages opens tdesktop's box: Everybody, or My contacts and Premium users, saved with `setNewChatPrivacySettings`; when TDLib's `can_set_new_chat_privacy_settings` is off the choices are locked, a toast explains Premium and the Premium button opens Premium. A fee set in another app shows as a third choice that Save keeps. Not verified live. Missing: setting a fee (price slider, "Remove fee" exceptions) |
| settings | Privacy rule exceptions (always/never share with) | M6 | in progress | "Always"/"Never" rows shown where the option leaves room for them, with tdesktop's count label; editing opens the contacts box with the list ticked, and picked users leave the other list. Missing: picking groups and non-contacts (groups already there stay) |
| settings | Blocked users | M6 | in progress | Settings > Privacy and Security > Blocked users (snapshot 324): Block user (a contact, then tdesktop's confirmation; blocks through TDLib), what blocking does, the count and the list (`getBlockedMessageSenders`) with tdesktop's status line, Unblock on each row and the profile on click. Not verified live (live test 35). Missing: more than the first 100, picking from chats rather than contacts, the empty list's animation |
| settings | Active sessions: list, terminate, terminate all, auto-terminate period | M6 | in progress | Privacy and Security > Active sessions (snapshot 325, loading state only): this device, Terminate all other sessions, incomplete logins and other devices (`getActiveSessions`) with tdesktop's device icons and colors, app line and place with last activity, a terminate button per row and the "If inactive for" box (`setInactiveSessionTtl`); terminating asks first. A row opens tdesktop's info box (application, system, IP, location, the date; "Terminate session" for other devices), and "Rename" next to This device sets the name kept in settings.json. Rows and boxes not seen rendered yet (live tests 36-37). Missing: a renamed device shows its new name after a restart (TDLib reads it at start), the big userpic's Lottie |
| settings | Logged-in websites (Log in with Telegram) | M6 | in progress | Privacy and Security > Connected websites (shown when there are any): Disconnect all websites, the list (`getConnectedWebsites`) with the bot, domain, browser, platform, place and date, a disconnect button per row and tdesktop's info box; disconnecting asks first and can block the bot (`disconnectWebsite`, `disconnectAllWebsites`). Not verified live (live test 38). Missing: polling every 30 s while open, the forum-shaped userpics |
| settings | Unconfirmed new login review and denial | M6 | todo | |
| settings | Passkeys management | M7 | todo | |
| settings | Two-step verification: set, change, hint, recovery email, remove | M6 | todo | |
| settings | Login email change | M6 | todo | |
| settings | Global auto-delete timer | M6 | in progress | Privacy and Security > Auto-Delete Messages (snapshot 326, loading state only): Off, 1 day, 1 week, 1 month (and a custom period set elsewhere) with radios; turning it on asks first, then saves with `setDefaultMessageAutoDeleteTime` and shows tdesktop's toast. Not verified live (live test 38). Missing: the Lottie timer, "Set Custom Time", applying to existing chats (the link is plain text) |
| settings | Account self-destruction period | M6 | in progress | "If away for..." shows TDLib's period (`getAccountTtl`) and opens tdesktop's box (1, 3, 6, 12, 18, 24 months) that saves with `setAccountTtl`. Not verified live; changing it needs the owner's OK. Missing: the box's "Delete account" menu |
| settings | Archive and mute new non-contacts | M6 | in progress | Shown when TDLib's `can_archive_and_mute_new_chats_from_unknown_users` is on; the toggle sets `archive_and_mute_new_chats_from_unknown_users`, keeping the other archive settings. Not verified live |
| settings | Suggest frequent contacts; delete cloud drafts; clear payment info | M6 | in progress | The frequent contacts toggle sets TDLib's `disable_top_chats`. Clear Payment and Shipping Info opens tdesktop's box (both ticked), asks again, then calls `deleteSavedOrderInfo` and `deleteSavedCredentials`; clearing needs the owner's OK in a live test. Missing: deleting cloud drafts; not verified live |
| settings | Sensitive content setting | M6 | in progress | Chat Settings shows "Disable filtering" when TDLib's `can_ignore_sensitive_content_restrictions` is on; the switch sets `ignore_sensitive_content_restrictions`; no age check box (tdesktop asks for 18+ first when the server wants it); history media is not blurred yet (row "Sensitive (18+) media blurred"); not verified live |
| settings | Chat settings: text and emoji options, large emoji, replace emoji | M6 | in progress | snapshot 327: "Large emoji" in Chat Settings, saved in settings.json; off, emoji-only messages are drawn as text in a bubble; no replace emoji, emoji suggestions, font family or text size; not verified live |
| settings | Chat settings: stickers suggestions, loop animated stickers | M6 | todo | |
| settings | Chat settings: default reaction (quick reaction) | M6 | todo | |
| settings | Chat settings: send by Enter or Ctrl+Enter | M6 | in progress | snapshots 143-146 and 327: the radios in Chat Settings (and the oxigram settings page), Cmd+Enter on macOS, wired to the compose field; not verified live yet |
| settings | Auto-download and autoplay settings | M6 | todo | |
| settings | Download folder and "ask where to save" | M6 | todo | |
| settings | Archive settings (keep unmuted chats archived, folders) | M6 | in progress | The "Archive settings" box from Chat Settings, as `ArchiveSettingsBox`: "Always keep archived" for unmuted chats, for chats from folders when that is off, and archive-and-mute new chats when TDLib allows it; each switch saves through `setArchiveChatListSettings` (unit test for the folders switch); not in the archive's context menu yet; not verified live |
| settings | Folders settings page | M6 | in progress | snapshot 328: the about text, "My folders" with each folder's chat count (TDLib's loaded chats, as tdesktop) and "shareable", opening the editor; the bin removes at once (asking first when the folder has the user's invite links); "Create new folder"; recommended folders; "Tabs view" on the left or at the top (settings.json, the tabs move at once); no Lottie icon, no drag to reorder on this page, no folder tags (Premium), no tab style radios, no folder limit box; not verified live |
| settings | Language: cloud language list, search, apply without restart | M6 | in progress | snapshot 338: the main page's "Language" row (with the current pack's own name) opens "Language" (`LanguageBox`): the search field and TDLib's languages (`getLocalizationTargetInfo`, official and installed) as radio rows with the name and native name; a query keeps rows where each word starts a word of either name (unit test `cargo test -p features language_box`), "No languages found." otherwise; a click switches the interface at once through `language_pack_id` and the pack's strings (`lang::switch_to`, as the intro's suggestion does) and OK closes; not verified live yet (live test 44; the snapshot has no TDLib, so its list is empty); no translation rows on top (M13), no recent / official split, no ⋮ menu (share, delete), no keyboard selection |
| settings | Translation options and do-not-translate languages | M13 | todo | |
| settings | Interface scale (100–300 %, follows system) | M6 | in progress | unit test (`cargo test -p features scale`: tdesktop's 50 % steps of 5 up to 300 % over the screen's scale, 200 % at least); snapshot 339: "Default interface scale" switch on and the slider with its percent under the OXIGRAM group; a new scale asks "Restart now" and oxigram starts again with the whole window zoomed through the vendored `gpui_macos` (ADR 0005 addendum); live: at 150 % the intro draws enlarged and clicks, small targets included, land where drawn; not verified: Linux and Windows ignore the scale; no live preview over the slider; the window keeps its point size, so content may be cut until it is resized |
| settings | Connection type and proxies: SOCKS5, MTProto, HTTP, list, check, share links | M6 | in progress | snapshots 331, 332 and 334: Advanced's "Connection type" row shows "Default (TCP used)", "Default (connecting...)" or "TCP with proxy" from TDLib's enabled proxy and connection state (read again when it changes); it opens "Proxy settings" (`ProxiesBox`): "Try connecting through IPv6" sets TDLib's `prefer_ipv6`, "Disable proxy" / "Use custom proxy" radios, each saved proxy with its server, "online", "connecting" or its ping (`pingProxy`), and Edit / Delete in its menu; "Add proxy" and Edit open "Edit proxy" (MTPROTO / SOCKS5 / HTTP, host, port, secret or user and password) that checks the fields (unit test `cargo test -p features proxy_box`) and saves through `addProxy` / `editProxy`; credentials stay out of logs and `Debug` (unit test `cargo test -p model proxies`); not verified live yet (live test 41); no system proxy (TDLib has none), no proxy for calls, auto-switch, clipboard import, share links or "Delete all"; delete without restore; web proxies saved elsewhere are not listed |
| settings | Data and storage: cache size limits, clear cache, storage usage | M6 | in progress | snapshot 333: Advanced's "Manage local storage" opens "Local storage": TDLib's cache (`getStorageStatistics`) by tdesktop's kinds (images, stickers, voice, video messages, GIFs, other media) with sizes and ticks, "Clear all" / "Clear selected" through `optimizeStorage` for those file types only (Passport files and notification sounds never), then the "{size} freed" toast; "No cached files" when empty; unit test `cargo test -p model storage`; Advanced's "Downloads" closes Settings and opens the downloads list; not verified live yet (live test 41, clearing only with the owner's OK); no chart, device usage line, size or age limits, clearing progress box or per-chat usage |
| settings | Power saving and animation toggles | M8 | in progress | snapshots 336-337: "Battery and Animations" opens "Power Usage" (`PowerSavingBox`): tdesktop's groups (Animated Stickers, Animated Emoji, Animations in Chats with their items, Animations in Calls, Interface animations) with toggles; a group's toggle sets all of it, its row opens the items as checkboxes; Save keeps them in settings.json in tdesktop's bits (unit test `cargo test -p features power_saving`); "Interface animations" off ends `ui::anim` animations (boxes, the message menu's 150 ms fade, the pull card) and ripples at once; "Autoplay in chat" (stickers) off shows TGS and video stickers' first frame and no Premium effect; "Animated emoji" in chat off shows animated and custom emoji's first frame; "Reactions" off stops the strip's appear and the added reaction's animations; the soak's last phase turns all off (docs/perf.md); not verified live yet (live test 43); panel stickers and emoji, wallpapers, spoilers, effects and calls have nothing animating in oxigram yet; no "Save Power on Low Battery" (macOS low power state not read); no bold count label or arrow |
| settings | System window frame option | M7 | todo | |
| settings | Title bar in the theme's colors (macOS) | M8 | in progress | 2026-11-06 owner report: the window border did not match the client. The native title is hidden (`appears_transparent`) and OxiGram draws a 28 px bar in `titleBgActive`/`titleBg` with `titleFgActive`/`titleFg` and the `titleShadow` line, bold 13 px title, drag to move, double click to zoom, recolored when the window activates; only in the real app (snapshots keep their layout); not verified live; Windows and Linux keep the system frame |
| settings | Tray, launch at startup, start minimized, close to tray | M7 | in progress | Closing keeps the app running when the tray is available; otherwise the window minimizes. No startup or start-minimized settings. |
| settings | Calls settings: devices, peer-to-peer, accept calls on this device | M12 | in progress | snapshot 335: "Speakers and Camera" with "Output device" and "Input device" (the chosen name or "Default") that open tdesktop's chooser (Default and the system's devices from cpal, a radio applies at once, OK closes); the choice is saved in settings.json and voice messages, music and video sound play through it, voice messages record from the chosen microphone (both fall back to the system's when it is unplugged); "Accept calls on this device" reads and sets this session's `can_accept_calls` (`toggleSessionCanAcceptCalls`); "Open system sound preferences" opens macOS Sound settings; not verified live yet (live test 42); no microphone level test, separate call devices or camera section until calls (M12); peer-to-peer is in Privacy and Security |
| settings | Keyboard shortcuts page | M8 | todo | |
| settings | Experimental settings | M14 | todo | |
| settings | Local passcode and auto-lock timer | M7 | in progress | GPUI keyboard test covers creation and unlock. Fixed five-minute idle interval, configurable delay and live verification pending. |
| settings | Ask a question (support chat) and FAQ link | M6 | in progress | The main page's FAQ row opens the FAQ link; "Ask a Question" opens tdesktop's confirmation (`OpenAskQuestionConfirm`): "Ask a Volunteer" opens the support chat (`getSupportUser`, `createPrivateChat`; nothing is sent), "Telegram FAQ" opens the FAQ link. Not verified live |
| settings | Telegram features page link and About box | M6 | todo | |
| settings | Default interface for chats: one-column, two-column preferences | M2 | todo | |

## Themes and backgrounds (`window/themes/`, background boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| themes | Day and night themes, night mode toggle in the main menu | M6 | in progress | snapshot 327: Chat Settings' four tiles (Classic, Day, Tinted, Night) from tdesktop's embedded themes, with their palettes generated by style-gen; the choice and the day and night themes are saved in settings.json; while Auto-Night is on, a switch between day and night (tile or main menu) asks to turn it off first; no accent colors; the night background image waits for wallpapers; not verified live |
| themes | Follow the system dark mode | M7 | in progress | "Auto-Night Mode" in Chat Settings, on by default as in tdesktop: the app follows macOS appearance at start and when it changes; snapshots turn it off; not verified live |
| themes | Accent colors for the built-in themes | M6 | todo | |
| themes | Cloud themes: list, apply, create from current, share links | M6 | todo | |
| themes | Import and apply `.tdesktop-theme` files | M6 | todo | |
| themes | Theme editor (palette editing, export) | M6 | todo | |
| themes | Chat backgrounds: gallery, solid, gradient, pattern, blur, own image | M6 | todo | |
| themes | Per-chat themes and per-chat wallpapers | M6 | todo | |
| themes | Theme preview before applying | M6 | todo | |

## Window and navigation (`window/`, main menu)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| window | Main menu: account, My Profile, new group, new channel, contacts, calls, Saved Messages, settings | M2 | in progress | Entries route to their views, including Settings and Calls. Offline macOS snapshots verified Calls opens and shows a retry on a failed request. End-to-end coverage of all entries remains open. |
| window | Main menu: accounts list, night mode switch, version | M2 | in progress | The accounts list supports switching accounts and shows per-account unread badges. Night mode and the version are in the same menu. Full signed-in coverage remains open. |
| window | Section slide animations and back navigation | M8 | in progress | Panels slide in and chat, Archive and folder swipes show back arrows. Test input covered navigation offline on macOS. Physical gestures and remaining section transitions need verification. |
| window | Reduce startup and graceful shutdown latency | M8 | in progress | Offline macOS probes measured faster device lookup and receiver shutdown after the final TDLib client closed. Signed-in startup and database shutdown timing remain open. |
| window | Verify and package macOS, Linux and Windows builds | M8 | in progress | The arm64 macOS all-features build and local app packaging have been exercised. Linux and Windows have CI targets. Build and runtime verification on those platforms and their installers remain open. |
| window | Chat switcher (Ctrl+Tab) | M8 | todo | |
| window | Media preview on hover (stickers, GIFs) | M5 | in progress | Saved GIF tiles and installed TGS stickers animate on hover. Sticker video previews and live verification remain open. |
| window | Separate windows per chat, restored on restart | M8 | todo | |
| window | Lock screen (passcode) | M7 | in progress | Startup and close lock policy, hidden notification previews, offline verifier tests. Native account checks pending. |
| window | Set up a login email when the server asks for it | M6 | todo | |
| window | Toasts and layer boxes with the tdesktop look | M2 | in progress | snapshots: boxes (M1, M2) and the archive toast (26), centered, fading in 200 ms, out 1 s after its duration (`features::toast`); one toast at a time where tdesktop stacks them; no icon or link toasts yet; not verified: no API credentials yet, so no live account |

## Notifications and OS integration (`window/notifications_*`, `platform/`, `core/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| notifications | Native notifications on macOS, Windows and Linux | M7 | in progress | Native desktop banners for messages, mentions and reactions; TDLib removal and read updates dismiss matching notifications. Live verification with a signed-in client remains open. |
| notifications | Quick reply and mark as read from a notification | M7 | todo | |
| notifications | Built-in notification popups (position, count) as an alternative | M7 | todo | |
| notifications | Grouping, sound, do-not-disturb and focus handling | M7 | todo | |
| platform | Tray icon with menu and unread count | M7 | in progress | Open and Quit use the macOS menu bar, Windows notification area, or a Linux StatusNotifierItem host. No unread count on the tray icon. |
| platform | Dock / taskbar unread badge | M7 | todo | |
| platform | macOS Dock menu and global menu bar | M7 | todo | |
| platform | macOS Touch Bar | M7 | todo | |
| platform | Windows taskbar thumbnail buttons and jump list | M7 | todo | |
| platform | Linux X11 and Wayland, including native title bar and portals | M7 | todo | |
| platform | Native file dialogs | M4 | todo | |
| platform | Launch at startup | M7 | todo | |
| platform | Screenshot protection for protected chats | M7 | todo | |
| platform | Sleep, wake and network change handling | M7 | todo | |
| platform | Current location for the location picker | M7 | todo | |
| platform | Outdated OS warning bar | M7 | todo | |
| links | `tg://` links and `https://t.me` links open in oxigram | M7 | todo | |
| links | All internal link types: users, chats, messages, invites, stickers, proxies, themes, settings, bots, games, stories, boosts, gifts | M7 | todo | |
| links | Phone number and bank card menus from text | M3 | in progress | see the history row on emails, phone numbers and bank cards |
| core | Single instance: a second launch activates the running one and passes links | M7 | todo | |
| core | Keyboard shortcuts as in tdesktop (quit, lock, search, folders, chat navigation) | M8 | todo | |
| core | Accessibility: screen readers through AccessKit | M8 | todo | |
| core | IME for CJK and other input methods | M8 | todo | |
| core | HiDPI and fractional scaling | M8 | todo | |
| core | Application update check and install for oxigram releases | M8 | in progress | Ed25519 manifest, newer-version and layout checks. Published signed update and restart pending. |
| core | Crash report window | — | not applicable | Uploads Telegram Desktop crash dumps to Telegram's own crash server |
| core | "What's new" changelog messages after an update | — | not applicable | Describe Telegram Desktop's own releases |
| core | Linux protected install (updater privilege split) | — | not applicable | Part of Telegram Desktop's own updater |

## Secret chats and topics (M9)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| secret | Start a secret chat with a user | M9 | todo | |
| secret | Accept an incoming secret chat; waiting and closed states | M9 | todo | |
| secret | Encryption key visualization | M9 | todo | |
| secret | Self-destruct timer and destroying messages | M9 | todo | |
| secret | Secret chat restrictions (no forwards, screenshot notices) | M9 | todo | |
| topics | Forum topic list with per-topic unread, mentions and reactions | M9 | in progress | Forum supergroups open a paginated list with previews and counts. Each topic has a separate history and send target. Counts refresh on opening and returning. Offline tests cover routing and isolation. |
| topics | Topic tabs in the chat (subsection tabs) | M9 | todo | |
| topics | Create, edit (title, icon), close, reopen, hide, pin and delete topics | M9 | todo | |
| topics | Topic notifications and mute | M9 | todo | |
| topics | Bot forum topics in private chats | M10 | todo | |

## Bots (`inline_bots/`, bot keyboards, mini apps)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| bots | Reply keyboards (resize, one-time, placeholder, remove) | M10 | todo | |
| bots | Inline keyboards: callback, URL, switch inline, copy, pay, login, web app, user/chat requests | M10 | todo | |
| bots | Callback answers as toast or alert | M10 | todo | |
| bots | Commands menu button and command list | M10 | todo | |
| bots | Inline mode: results panel with all layouts, switch to PM | M10 | todo | |
| bots | Recent inline bots | M10 | todo | |
| bots | Prepared inline messages from mini apps | M10 | todo | |
| bots | Mini apps (Web Apps) through the system webview | M10 | todo | |
| bots | Mini apps: fullscreen, permissions, device storage, downloads, location, sharing | M10 | todo | |
| bots | Attachment menu bots and main mini app buttons | M10 | todo | |
| bots | Login widget links (URL authorization box) | M10 | todo | |
| bots | Games (open game URL, scores) | M10 | todo | |
| bots | Add a bot to a group or channel with rights | M10 | todo | |
| bots | Managed bots: create and manage bots | M10 | todo | |
| bots | Bot verification badges | M10 | todo | |
| bots | Business chatbots connection | M13 | todo | |

## Stories (`media/stories/`, stories data)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| stories | Stories strip in the chat list, expanded and collapsed | M11 | todo | |
| stories | Hidden (archived) stories of contacts | M11 | todo | |
| stories | Viewer: progress, pause, tap navigation, sibling transitions | M11 | todo | |
| stories | Captions with entities, full caption view | M11 | todo | |
| stories | Story areas: locations, reactions, links, weather, channel posts | M11 | todo | |
| stories | Reactions and replies to stories | M11 | todo | |
| stories | Recent viewers of own stories with reactions | M11 | todo | |
| stories | Reposts and sharing stories | M11 | todo | |
| stories | Stealth mode (Premium) | M13 | todo | |
| stories | Own stories: archive, pin to profile, albums | M11 | todo | |
| stories | Post a story (photo or video, privacy, caption) | M11 | todo | |
| stories | Story statistics | M13 | todo | |

## Calls (`calls/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| calls | One-to-one voice call with an official client | M12 | todo | |
| calls | One-to-one video call, camera switch | M12 | todo | |
| calls | Incoming call window with accept and decline | M12 | todo | |
| calls | Encryption emoji fingerprint, signal bars | M12 | todo | |
| calls | Active call top bar, mute, devices menu | M12 | todo | |
| calls | Screen sharing with source picker | M12 | todo | |
| calls | Call rating after the call | M12 | todo | |
| calls | Recent calls list | M12 | in progress | Calls opens from the main menu with avatars, direction arrows and local dates. Adjacent calls of the same type from one chat group by day. Scrolling loads older calls, and a row opens the most recent original message in that group. Offline macOS snapshots cover the populated, scrolled and error states. Signed-in pagination and redial remain unverified. |
| group-calls | Video chats in groups and channels: join, leave, mute, raise hand | M12 | todo | |
| group-calls | Members list with speaking indicators and volume per member | M12 | todo | |
| group-calls | Video grid and screen sharing in group calls | M12 | todo | |
| group-calls | Join as a channel; scheduled video chats | M12 | todo | |
| group-calls | Recording, title, invite links, admin controls | M12 | todo | |
| group-calls | RTMP live streams and live streams in the viewer | M12 | todo | |
| group-calls | Conference calls with end-to-end encryption | M12 | todo | |
| group-calls | Messages and paid reactions inside group calls | M12 | todo | |

## Payments, Stars and gifts (`payments/`, gifts boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| payments | Checkout panel for invoices: items, shipping, tips, total | M13 | todo | |
| payments | Card entry with tokenization (Stripe, SmartGlocal) and saved credentials | M13 | todo | |
| payments | 3-D Secure and provider pages | M13 | todo | |
| payments | Receipts | M13 | todo | |
| stars | Stars balance, top-up, transactions history | M13 | in progress | unit tests (`cargo test -p model stars`, `cargo test -p features stars`): "My Stars" (`Settings::Credits`) with the cover, "Top Up Balance" (TDLib's packages, "More Options" for the rest, prices in tdesktop's currency format) and the balance; All/Incoming/Outgoing tabs list the first 50 transactions (`getStarTransactions`) with the party, date, refund mark and signed amount. A package stops at TDLib's payment form (`getPaymentForm`) with a toast; no checkout. Missing: userpics and gift stickers on rows, the entry box, subscriptions, gifting Stars, paging. Not verified live |
| stars | Stars invoices, subscriptions and their management | M13 | todo | |
| stars | Gift Stars to a user | M13 | todo | |
| gifts | Send a gift (with message, anonymously) | M13 | in progress | unit test (`cargo test -p features gift`): Settings' "Send a Gift" opens "Gift Premium or Stars" (the contacts box over Settings), then "Gift Premium" with tdesktop's about ("See Features" opens the Premium page) and TDLib's periods (`getPremiumGiftPaymentOptions`) with prices; a period stops at TDLib's payment form. Missing: Star gifts (paid from the balance at once, so left out), the message, anonymity, the cover, stickers, birthdays first. Not verified live |
| gifts | Received gifts: show on profile, convert, upgrade, transfer, wear | M13 | todo | |
| gifts | Gift resale market with filters | M13 | todo | |
| gifts | Gift auctions | M13 | todo | |
| gifts | Gift crafting | M13 | todo | |
| gifts | Collectible usernames and numbers info | M13 | todo | |

## Premium and Business (`boxes/premium_*`, `settings/business/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| premium | Premium page with features and subscribe | M13 | in progress | snapshot 340 and unit tests (`cargo test -p features premium`, `cargo test -p features currency`): the gradient cover ("You are all set!" with the renewal text when subscribed), the periods with tdesktop's discount and per-month price, the features in the server's order (`getPremiumFeatures`) with the gradient icons, and "Subscribe for … per month", which stops at TDLib's payment form with a toast (a bot link is not followed: starting the bot would message it). Missing: feature previews, cover sticker and stars, the pinned button's glare. Not verified live |
| premium | Limit-reached boxes with upgrade | M13 | todo | |
| premium | Feature previews | M13 | todo | |
| premium | Gift Premium, gift codes, giveaways | M13 | todo | |
| premium | Boosts: boost a chat, boost links, boost list | M13 | todo | |
| business | Business hub page | M13 | in progress | snapshot 341 and unit tests (`cargo test -p model business`, `cargo test -p features business`): the cover ("unlocked" with Premium), the features in the server's order (`getBusinessFeatures`, tdesktop's fallback order) and, without Premium, the subscribe button that stops at the payment form; with Premium, "Sponsored Messages" with its switch (`toggleHasSponsoredMessagesEnabled`, read from the own full info) and the link to the ad platform. Missing: the rows open nothing yet (the preview box, the feature pages below). Not verified live |
| business | Away and greeting messages | M13 | todo | |
| business | Quick replies with shortcuts and editor | M13 | todo | |
| business | Working hours and location | M13 | todo | |
| business | Chat intro and business chat links | M13 | todo | |
| business | Chatbots for business | M13 | todo | |

## Instant View, rich messages and export (`iv/`, `export/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| iv | Instant View pages in a separate window | M13 | todo | |
| iv | Instant View search and zoom | M13 | todo | |
| iv | Rich messages (articles with blocks, media, formulas) | M13 | todo | |
| iv | Rich message editor: blocks, lists, tables, media, formulas | M13 | todo | |
| iv | Export a rich message to HTML | M13 | todo | |
| export | Export Telegram data: settings (types, size limits, period, format) | M13 | todo | |
| export | Export writers: HTML, JSON, HTML and JSON | M13 | todo | |
| export | Export progress with the top bar and cancel | M13 | todo | |
| export | Export a single chat's history | M13 | todo | |

## Editor (`editor/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| editor | Photo editor: crop, rotate, flip | M13 | todo | |
| editor | Paint: brushes, colors, undo | M13 | todo | |
| editor | Text, stickers and shapes on photos | M13 | todo | |
| editor | Video editor: trim, quality, audio track | M13 | todo | |
| editor | Draw to reply | M13 | todo | |

## Statistics and earnings (`info/statistics/`, `info/channel_statistics/`, `statistics/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| stats | Channel statistics with charts (growth, followers, views, sources, languages) | M13 | todo | |
| stats | Group statistics | M13 | todo | |
| stats | Message and story statistics, public forwards | M13 | todo | |
| stats | Chart interactions: zoom, filters, point details | M13 | todo | |
| stats | Export statistics (XLSX) | M13 | todo | |
| stats | Channel revenue in TON and Stars with withdrawal | M13 | todo | |
| stats | Bot earnings and the Stars affiliate program | M13 | todo | |
| stats | Giveaways: create and view | M13 | todo | |

## Passport, AI and translation (`passport/`, `boxes/translate_*`, AI boxes)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| passport | Telegram Passport authorization forms | M13 | todo | |
| passport | Identity documents, scans, translations, address | M13 | todo | |
| passport | Phone and email verification inside Passport | M13 | todo | |
| translate | Translate a message or selection | M13 | todo | |
| translate | Auto-translate in channels | M13 | todo | |
| ai | AI tones management | M13 | todo | |
| ai | Create with AI for rich messages | M13 | todo | |

## TON wallet (`wallet/`, `gram/`)

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| wallet | Wallet panel: card, balance, history | M13 | todo | |
| wallet | Create, import, back up (secret phrase) and delete a wallet | M13 | todo | |
| wallet | Send and receive TON, gasless transfers | M13 | todo | |
| wallet | Collectibles (NFTs) and moving gifts | M13 | todo | |
| wallet | Card customization (stickers, backgrounds) | M13 | todo | |
| wallet | Key protection with the OS keychain | M13 | todo | |
| wallet | TON Connect: connect to dApps, approve requests | M13 | todo | |
| wallet | TON transfers between users in chats | M13 | todo | |

## Other

| Area | Feature | Milestone | Status | Verified |
|---|---|---|---|---|
| other | Emoji stake (dice bets in Stars) | M13 | todo | |
| other | About Cocoon box | M13 | todo | |
| other | Fact checks on channel posts (view and edit) | M13 | todo | |
| other | Telegram support account tools (templates, autocomplete) | — | not applicable | Only for Telegram support staff accounts |
