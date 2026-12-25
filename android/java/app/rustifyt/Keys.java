package app.rustifyt;

import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/** Nothing to see: where the keyboard writes, as the program draws its own fields. */
final class Keys extends View {
    private String shaping = "";
    private boolean open;

    Keys(Context c) {
        super(c);
        setFocusable(true);
        setFocusableInTouchMode(true);
    }

    void show(boolean on) {
        open = on;
        InputMethodManager m = getContext().getSystemService(InputMethodManager.class);
        shaping = "";
        if (on) {
            requestFocus();
            m.restartInput(this);
            m.showSoftInput(this, 0);
        } else {
            m.hideSoftInputFromWindow(getWindowToken(), 0);
            clearFocus();
        }
    }

    boolean wanted() {
        return open;
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo e) {
        e.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
        e.imeOptions = EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        return new BaseInputConnection(this, false) {
            @Override
            public boolean commitText(CharSequence t, int at) {
                shaping = "";
                Bridge.event("preedit", "");
                if (t.toString().equals("\n")) Bridge.event("key", "enter");
                else if (t.length() > 0) Bridge.event("text", t.toString());
                return true;
            }

            @Override
            public boolean setComposingText(CharSequence t, int at) {
                shaping = t.toString();
                Bridge.event("preedit", shaping);
                return true;
            }

            @Override
            public boolean finishComposingText() {
                if (!shaping.isEmpty()) commitText(shaping, 1);
                return true;
            }

            @Override
            public boolean setComposingRegion(int from, int to) {
                return true;
            }

            @Override
            public CharSequence getTextBeforeCursor(int n, int flags) {
                return shaping;
            }

            @Override
            public CharSequence getTextAfterCursor(int n, int flags) {
                return "";
            }

            @Override
            public boolean deleteSurroundingText(int before, int after) {
                for (int i = 0; i < Math.min(before, 200); i++) Bridge.event("key", "back");
                for (int i = 0; i < Math.min(after, 200); i++) Bridge.event("key", "delete");
                return true;
            }

            @Override
            public boolean performEditorAction(int action) {
                finishComposingText();
                Bridge.event("key", "enter");
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent k) {
                if (k.getAction() == KeyEvent.ACTION_DOWN) {
                    switch (k.getKeyCode()) {
                        case KeyEvent.KEYCODE_DEL:
                            Bridge.event("key", "back");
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
                            if (c > 31) Bridge.event("text", new String(Character.toChars(c)));
                    }
                }
                return true;
            }
        };
    }
}
