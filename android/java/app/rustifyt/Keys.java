package app.rustifyt;

import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.text.BreakIterator;

/**
 * Nothing to see: where the keyboard writes, as the program draws its own fields. Each letter goes
 * to the field at once, also those of a word the keyboard may still change: then it's said how many
 * characters to take away and what goes in their place.
 */
final class Keys extends View {
    /** What is before the caret in the field, and where the word that may change starts, or -1. */
    private final StringBuilder said = new StringBuilder();
    private int word = -1;
    private boolean open;
    /** Between these the keyboard is told only once how things are. */
    private int batch;

    Keys(Context c) {
        super(c);
        setFocusable(true);
        setFocusableInTouchMode(true);
    }

    void show(boolean on) {
        InputMethodManager m = getContext().getSystemService(InputMethodManager.class);
        if (on) {
            boolean first = !open || !isFocused();
            open = true;
            requestFocus();
            if (first) m.restartInput(this);
            m.showSoftInput(this, 0);
        } else {
            open = false;
            word = -1;
            m.hideSoftInputFromWindow(getWindowToken(), 0);
            clearFocus();
        }
    }

    /** The field changed by itself, or it's another one. */
    void typed(String before) {
        said.setLength(0);
        said.append(before);
        word = -1;
        if (open) getContext().getSystemService(InputMethodManager.class).restartInput(this);
    }

    /** What's from `from` on becomes `with`. */
    private void write(int from, String with) {
        String old = said.substring(from);
        int same = 0;
        int most = Math.min(old.length(), with.length());
        while (same < most && old.charAt(same) == with.charAt(same)) same++;
        // Not through the middle of an emoji.
        if (same > 0 && Character.isHighSurrogate(old.charAt(same - 1))) same--;
        int away = old.codePointCount(same, old.length());
        String put = with.substring(same);
        said.setLength(from);
        said.append(with);
        if (away > 0 || !put.isEmpty()) Bridge.event("edit", away + ":" + put);
    }

    private void tell() {
        if (batch > 0) return;
        int n = said.length();
        getContext().getSystemService(InputMethodManager.class).updateSelection(this, n, n, word, word < 0 ? -1 : n);
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo e) {
        e.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
        e.imeOptions = EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        e.initialSelStart = said.length();
        e.initialSelEnd = said.length();
        word = -1;
        batch = 0;
        return new BaseInputConnection(this, false) {
            @Override
            public boolean beginBatchEdit() {
                batch++;
                return true;
            }

            @Override
            public boolean endBatchEdit() {
                if (batch > 0 && --batch == 0) tell();
                return batch > 0;
            }

            @Override
            public boolean commitText(CharSequence t, int at) {
                String s = t.toString();
                boolean enter = s.endsWith("\n");
                write(word < 0 ? said.length() : word, s.replace("\n", ""));
                word = -1;
                if (enter) Bridge.event("key", "enter");
                tell();
                return true;
            }

            @Override
            public boolean setComposingText(CharSequence t, int at) {
                if (word < 0) word = said.length();
                write(word, t.toString().replace("\n", " "));
                if (word == said.length()) word = -1;
                tell();
                return true;
            }

            @Override
            public boolean finishComposingText() {
                word = -1;
                tell();
                return true;
            }

            @Override
            public boolean setComposingRegion(int from, int to) {
                int a = Math.max(0, Math.min(from, to));
                // Only what ends at the caret, as nothing is known after it.
                word = Math.max(from, to) == said.length() && a < said.length() ? a : -1;
                tell();
                return true;
            }

            @Override
            public CharSequence getTextBeforeCursor(int n, int flags) {
                return said.substring(Math.max(0, said.length() - Math.max(0, n)));
            }

            @Override
            public CharSequence getTextAfterCursor(int n, int flags) {
                return "";
            }

            @Override
            public CharSequence getSelectedText(int flags) {
                return null;
            }

            @Override
            public int getCursorCapsMode(int types) {
                return android.text.TextUtils.getCapsMode(said, said.length(), types);
            }

            @Override
            public ExtractedText getExtractedText(ExtractedTextRequest r, int flags) {
                ExtractedText x = new ExtractedText();
                x.text = said.toString();
                x.partialStartOffset = -1;
                x.partialEndOffset = -1;
                x.selectionStart = said.length();
                x.selectionEnd = said.length();
                return x;
            }

            @Override
            public boolean deleteSurroundingText(int before, int after) {
                // The word that is being written stays.
                int end = word < 0 ? said.length() : word;
                int from = Math.max(0, end - Math.max(0, before));
                if (from > 0 && from < said.length() && Character.isLowSurrogate(said.charAt(from))) from--;
                String kept = said.substring(end);
                write(from, kept);
                if (word >= 0) word = from;
                for (int i = 0; i < Math.min(after, 200); i++) Bridge.event("key", "delete");
                tell();
                return true;
            }

            @Override
            public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                int end = word < 0 ? said.length() : word;
                int n = Math.min(Math.max(0, before), said.codePointCount(0, end));
                return deleteSurroundingText(end - said.offsetByCodePoints(end, -n), after);
            }

            @Override
            public boolean performEditorAction(int action) {
                word = -1;
                Bridge.event("key", "enter");
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent k) {
                if (k.getAction() == KeyEvent.ACTION_DOWN) {
                    switch (k.getKeyCode()) {
                        case KeyEvent.KEYCODE_DEL:
                            back();
                            break;
                        case KeyEvent.KEYCODE_FORWARD_DEL:
                            Bridge.event("key", "delete");
                            break;
                        case KeyEvent.KEYCODE_ENTER:
                            Bridge.event("key", "enter");
                            break;
                        case KeyEvent.KEYCODE_DPAD_LEFT:
                            Bridge.event("key", "left");
                            break;
                        case KeyEvent.KEYCODE_DPAD_RIGHT:
                            Bridge.event("key", "right");
                            break;
                        default:
                            int c = k.getUnicodeChar();
                            if (c > 31) commitText(new String(Character.toChars(c)), 1);
                    }
                }
                return true;
            }
        };
    }

    /** One letter less, or a whole emoji. */
    private void back() {
        int end = said.length();
        if (end == 0) {
            // Something may be chosen in the field.
            Bridge.event("edit", "1:");
            return;
        }
        BreakIterator letters = BreakIterator.getCharacterInstance();
        letters.setText(said.toString());
        int from = letters.preceding(end);
        if (from == BreakIterator.DONE) from = 0;
        write(from, "");
        if (word >= from) word = -1;
        tell();
    }
}
