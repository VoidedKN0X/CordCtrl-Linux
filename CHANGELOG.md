# Changelog

What changed in each release of CordCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/CordCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.CordCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.28 (2027-01-02)

**Improved:** With the phone on its side and the keyboard open, a long title takes one line instead of two, and the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date.

## v1.0.27 (2027-01-01)

**A custom status ends when it should.** With an end time set, CordCtrl kept showing the status after that time and sent it to Discord again. Now it is gone at its end, here and there.

**Numbers as you write them.** In German, French and Dutch the size of a file has a comma: 3,8 MB.

**Settings saved for the first time are always kept.** Rarely, a file that was read at the very moment it was first saved counted as unreadable until the next start. That was found in a test, never seen in the app.

Seen on a PC with the phone's system: a status that ended while Online and while Invisible (you stay invisible), with a made-up server; the sign-in is still there after the update; 18 pages in German and French on a screen of 360 points, also with larger text; starting with the app lock's file cut short, missing and damaged: CordCtrl stayed locked; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: a status that ends.

## v1.0.26 (2026-12-31)

**A custom status keeps its end.** When you opened a custom status that ends by itself and saved it again, for example to correct a word, it stayed for ever: the end was reset to "Don't clear" without a word. Now the time it ends, for example "18:41", is the first choice and stays chosen until you pick another one. If you changed a status in an earlier version and it should have ended, look at it once.

**"Today" ends at midnight.** It meant 24 hours before, so a status set in the evening was still there the next evening.

Seen on a PC with the phone's system and a made-up server: a status with an end changed and saved, then set to "Don't clear" and to "Today", each time with what the server got. Every page in German and French on a screen of 360 points; at rest at most 10 ms of processor time in 30 seconds; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from 1.0.25 with a PIN, a wrong and the right PIN, five starts, and a status with an end changed and opened again. Not tried: a real Discord account with this version.

## v1.0.25 (2026-12-31)

**Fixed:** **GIFs no longer stop the app.** On the Fairphone 6 a GIF of some sizes, for example 640 x 352, made the whole app stand still as soon as it started over: the phone's video chip gets stuck there. CordCtrl now plays GIFs with the processor. That takes more of the processor than with the chip while one plays. The word "GIF" on a picture was hard to read; it is white on dark now. A page that was open while the phone was on its side fits the screen again afterwards in large text. After a window to save a file, the app could now and then close by itself; that is fixed. Tested on a Fairphone 6 with a made-up server: GIFs of 640 x 352 and 1280 x 720 playing round after round, a jump in one, and the update from 1.0.24 with a PIN. On a PC with the phone's system: 400 starts with and without a PIN, settings saved to a file and restored, the pages at 360 pixels wide in German and French. Not tried: the real Discord.

## v1.0.24 (2026-12-30)

**Fixed: "Forgot PIN?" asks the keyring first.** When the phone's keyring stayed shut, what CordCtrl keeps on the phone could already be erased although the app lock stayed on. Now nothing is erased until the keyring is open.

**Better in German:** on a narrow screen with large text, "Benachrichtigungen" in Settings breaks where it should.

Checked on a PC with the phone's system and made-up data: "Forgot PIN?" with the phone's question refused, the keyring's question closed, not answered, and answered after 25 seconds, and with the PIN typed in the meantime; the pages on a screen of 360 points, in German and French, also with large text. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: a real finger on the screen.

## v1.0.23 (2026-12-30)

**Fixed:** turning the app lock off could lose a sign-in saved at that very moment. It is now kept.

**Better with large text:** the words in empty text fields are shown whole, and short messages no longer break a word.

**Better in German:** dates have their dot: "30. Dezember". The last line of the page about you is translated.

Checked on a PC with the phone's system and made-up data: the app lock turned off while a sign-in was saved again and again; the pages in German and French with large text and long names; the app lock turned on and off with both keyring services; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: a real finger on the screen.

## v1.0.22 (2026-12-30)

**Fixed: a keyring that answers late.** If your phone's keyring still waits for its password when you type your PIN, the lock page now says "Waiting for the keyring" and CordCtrl opens by itself as soon as the password is given. Before, it gave up and you had to type the PIN again.

**Fixed: buttons that broke a word in two**, such as "Message" on a profile and "Post" in German.

**Long names:** channels, categories and the place of something found go on in a second line, channels at very large text also in a third. The name of the open tab is whole at very large text.

Tested on a Fairphone 6: updating over 1.0.21 with an app PIN, a wrong and a right PIN, five starts from the lock page, and large text. The rest was seen in the same system on a PC, with a made-up server; the start was repeated 200 times there. Turning the phone itself and a finger on the screen were not tried.

## v1.0.21 (2026-12-30)

**The sign-in page fits in very large text:** both buttons ("Sign in with a QR code" and the one for Discord's page) show their whole text over more lines, also in German and French. So do the titles at the top of a page and the small headings between rows.

**JPEG XL pictures aren't opened any more,** whatever their name says: a damaged one could keep a processor core busy until CordCtrl was closed. The usual empty place shows instead. An avatar in a notification passes the same check before your phone gets it.

**The lock page on its side.** It starts at its top and goes back there after a wrong PIN, so "Wrong PIN" is in sight.

Tested on a PC with the phone's system and a made-up server: 19 pages in German and French in very large text and with long names; a chat with damaged pictures; notifications with an avatar as PNG, WebP, GIF, moving WebP and moving PNG, and with damaged ones; the PIN page with a keyboard and by touch, upright and on its side, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, with the same made-up server: the update from 1.0.20 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: Discord itself, the phone's own password prompt and fingerprint reader.

## v1.0.20 (2026-12-30)

**Fixed: the send button stays on the screen.** A poll, an embed or a button of a bot with a long part without spaces could make a chat wider than the screen, with the send button outside it. Such texts now go on in the next line. The same for long names on a profile and on the You page; a long role name ends in "...".
"Forgot PIN?" now says rightly that your phone asks for its password, not for your fingerprint.

**The app lock.** With a keyboard, Enter gives your PIN also when a digit button has the focus; before, it typed that digit. After "Forgot PIN?" and Cancel you can type at once. And "Forgot PIN?" erases nothing any more if you opened the app with your finger while your phone was still asking for its password.

Tested on a PC with the phone's system and a made-up server: a chat with a poll, a link of 300 characters and a long file name in normal and very large text, upright, on its side and with the height an open keyboard leaves, with a message sent each time; the pages with long names in normal text, the pages in German and French in very large text; the PIN page with a keyboard, the PIN page and its questions in German and French in very large text upright and on its side; "Forgot PIN?" refused, agreed to, and agreed to after the app was opened by a made-up fingerprint. On a Fairphone 6: the update from an earlier build with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: Discord itself, the phone's own password prompt and fingerprint reader.

## v1.0.19 (2026-12-29)

"Mark unread" now lasts: the chat stays unread while you scroll in it, leave the app and come back, or lose the connection for a moment. Opening the chat again, sending something in it or "Mark as read" ends that. With a finger on a code block the chat scrolls instead of marking text. Tested with a real touch on a PC with the phone's system and a stand-in for Discord; on a Fairphone 6 "Mark unread" with scrolling and leaving the chat, and the update from 1.0.18 with PIN unlock and a restart were checked, with a mouse pointer instead of a finger. The real Discord was not used for testing.

## v1.0.18 (2026-12-29)

In a conversation shorter than the screen, a second message in a row did not appear until the next one came, and after deleting a message the texts of all others were gone; now every message is shown at once. Lists that could not be loaded say so and have a Retry button. Conversations and lists keep less in memory: rows that were drawn anew stayed in memory (in a test on a PC, 15 MB for 24 times, now none). A long new forum post scrolls along while you type, and in a low window the field you type in comes back into sight when you turn the phone. Tested on a PC with the phone's system and a stand-in for the server, at normal and double text size; on a Fairphone 6 messages one after another in a short conversation, the menu of a message, and the update from 1.0.17 with an app PIN, a change of the PIN and a restart were also checked.

## v1.0.17 (2026-12-28)

With the phone on its side and the keyboard open, the message field stays on the screen: suggestions, the top bar and in the end the messages make room, and come back afterwards. After turning the phone, the last lines of a long message are no longer missing. In large text, long button texts take two lines instead of being cut off. The key your sign-in is encrypted with is now read back from the keyring before it is used. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in CordCtrl. Tested on a PC with the phone's system, with a stand-in for Discord: writing at every window height, upright and sideways, in normal and large text. On a Fairphone 6: writing and sending in a chat, and the update with an app PIN from a test build of the 1.0.16 code, with a change of the PIN and a restart. Writing sideways with the phone's own keyboard was not tried, and Discord itself neither.

## v1.0.16 (2026-12-28)

A status that Discord refuses, a custom status too, no longer stays on screen as if it had worked: the one from before comes back, with a message. The same goes for a refused "Mark unread". A message that comes in no longer moves the keyboard's place on a server's page after you folded a section. Tried on a PC with the phone's system and on a Fairphone 6, both with a stand-in for Discord: a refused status, a custom status that is taken and its removal refused, "Mark unread" refused and taken, a section folded with a message coming in after it; on the phone also the update with an app PIN, from a test build of the 1.0.15 code; on the PC also a status that is taken and a newer one chosen before the refusal arrives. Discord itself was not tried.

## v1.0.15 (2026-12-27)

A message that wasn't sent stays in its place until you send or delete it, also after leaving the chat, and "Try again" sends it with its reply and its file; one that did arrive is no longer shown as failed. (It isn't kept when you close CordCtrl.) The app lock could go off again behind its own page when the phone locked right after you had set it up; it now stays on. Your sign-in is only given up when Discord itself refuses it, not for a page in between that asks for a login. A long press is no longer lost while the list changes. If the app locks while you change your PIN or turn the lock off, that ends and nothing is changed behind it; when you leave Settings during the question for your finger, the reader is given back. At large text buttons, the emoji page, thread names and long messages fit the screen. After a reaction or an edit the text of a message could disappear, or a large gap appear below it, until you scrolled; now it stays. What CordCtrl says while a sheet is open is on that sheet, not behind it. The search page and your custom status open with the cursor in the text. Of several pictures the one you tapped opens, and zooming in keeps the spot you tapped. A picture that can't be shown says so; one with too many pixels could take all of the phone's memory. Tried on a PC with the phone's system, with made-up accounts and a stand-in server and fingerprint reader, in English, Dutch, German and French; on a Fairphone 6 with the same stand-ins: the update from 1.0.14 with its PIN and sign-in, the lock and a restart, sending, editing, reacting and copying, a reply kept when you leave the chat, unsent messages with "Try again" and delete, a login page in between and a refused sign-in, pictures, a new post, search and the custom status; a real finger and real servers were not tried.

## v1.0.14 (2026-12-26)

**Fixed:** A message you were typing no longer disappears when you leave the chat: the text, and the message you were replying to, are there again when you come back, also after the app lock. An edit that couldn't be sent keeps its text. The text is only kept while CordCtrl runs, not on the phone's storage. The text field stays active after you tap Send. CordCtrl says so when a setting can't be saved, for example because the storage is full. The PIN pages opened from Settings have a back button, and turning on fingerprint unlock asks for your PIN first. A chat or page that another program asks for while CordCtrl is locked waits until you unlock it, and only the last one asked for opens. Only CordCtrl's own notifications can mark a channel as read; "Mark as read" on notifications from before this update does nothing. Tried on the phone with made-up data and a stand-in server: all of the above, and the update from 1.0.13 with a PIN. The fingerprint part was tried with a stand-in reader, not with a real finger. Kept texts after switching accounts were only checked by automatic tests; "Mark as read" after a restart, after signing out and after \"Forgot PIN?\" was not tried.

## v1.0.13 (2026-12-25)

**Fixed:** videos and voice messages now pause while the app is locked or another app is in front, and nothing is marked as read there. A change the server answers by sending it on to another page or address (sending, deleting, a setting) is no longer counted as done; the app says so. A damaged settings or lock file is kept under another name and you are told once; the app lock stays on and covers open dialogs too. The keys of the PIN page no longer move when a message appears.

**New:** haptic feedback in the same places as the Android version. It follows the phone's own feedback setting.

Tested on a Fairphone 6 with made-up servers and messages: damaged files, a silent keyring, the PIN page, and updating from 1.0.12 with a PIN set. Changes that are sent on were only tried in automatic tests. Not tested: a real Discord account. The haptics were checked without anyone feeling them on the phone.

## v1.0.12 (2026-12-24)

With large text the page no longer runs past the screen while the connection is being retried. Friends, opened from You, is now called Friends. A profile no longer opens with a text cursor in it. The app lock now uses the same time keeping as the other Ctrl apps.

## v1.0.11 (2026-12-24)

**Fixed:** when this phone's keyring doesn't answer at the start, CordCtrl no longer acts as if you were signed out. It says what is wrong, changes nothing and goes on by itself. A PIN that couldn't be checked doesn't count as a wrong one, the lock stays on while your sign-in can't be read, and the wait after wrong PINs no longer begins again when the app restarts. Also new on the You page: report a bug, source code, licence and support.

## v1.0.10 (2026-12-23)

While CordCtrl is locked, its PIN page no longer wakes the phone twice a second.

## v1.0.9 (2026-12-23)

"Forgot PIN?" now asks twice, deletes the Discord sign-in and the saved pictures first and takes the lock off last. If the app is stopped halfway, the reset is finished at the next start, before anything is shown.

## v1.0.8 (2026-12-22)

The statuses you can choose line up again, messages in Mentions, pinned messages, forum posts and threads no longer have a second frame around them, the sign-in page's title is no longer cut off, and the app says in Dutch, French and German why a sign-in code stopped working.

## v1.0.7 (2026-12-22)

**New:** a Reply button on message notifications. It opens the chat ready to type: as a reply to that message in servers and group chats, as a plain message between two people.

## v1.0.6 (2026-12-22)

Messages about a failed connection or a file that cannot be read or written no longer show the system's own text such as "Connection refused (os error 111)": they say what happened in plain words, in English, Dutch, French and German.

## v1.0.5 (2026-12-22)

With the app lock on, your Discord sign-in is now stored encrypted with the lock, so nothing can read it before CordCtrl was unlocked (after the phone restarts, notifications start again once you have unlocked CordCtrl). Pictures in messages and link previews are only ever loaded from Discord itself, never from the linked site. A security update for the QR sign-in, and tapping the open tab goes back to the top.

## v1.0.4 (2026-12-18)

The app lock is harder to get around: it stays on when its settings file is removed, the wait after wrong PINs survives a restart, the app locks when the phone's screen locks, and Forgot PIN asks for the phone's password first. Messages appear above the tab bar. The sign-in window only reads your login on Discord's own pages, and links that leave Discord open in the browser.

## v1.0.3 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.2 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.1 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.0 (2026-12-14)

First release.
