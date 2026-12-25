package app.rustifyt;

import android.Manifest;
import android.app.NativeActivity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Locale;
import java.util.TimeZone;

/** The window. All that is seen in it is drawn by the program in Rust. */
public final class MainActivity extends NativeActivity {
    static final int LOGIN = 1, PHOTO = 2, HEAR = 3, MUSIC = 4, TELL = 5, PAIR = 6, HEADSET = 7;
    Keys keys;
    boolean autoSmall;
    private String words = "";

    @Override
    protected void onCreate(Bundle saved) {
        Bridge.main = this;
        try {
            // Read by the program before anything else.
            android.system.Os.setenv("XDG_DATA_HOME", getFilesDir().getAbsolutePath(), true);
            android.system.Os.setenv("HOME", getFilesDir().getAbsolutePath(), true);
            android.system.Os.setenv("TMPDIR", getCacheDir().getAbsolutePath(), true);
            android.system.Os.setenv("RUSTIFYT_MUSIC", android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_MUSIC).getAbsolutePath(), true);
            android.system.Os.setenv("RUSTIFYT_NAME", Build.MANUFACTURER + " " + Build.MODEL, true);
            android.system.Os.setenv("TZ", TimeZone.getDefault().getID(), true);
            android.system.Os.setenv("LANG", Locale.getDefault().toLanguageTag(), true);
        } catch (android.system.ErrnoException ignored) {
        }
        System.loadLibrary("rustifyt");
        Bridge.event("hello", "");
        super.onCreate(null);
        keys = new Keys(this);
        addContentView(keys, new ViewGroup.LayoutParams(1, 1));
        Window w = getWindow();
        if (Build.VERSION.SDK_INT >= 30) {
            w.setDecorFitsSystemWindows(false);
        } else {
            w.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        w.getDecorView().setOnApplyWindowInsetsListener((v, i) -> {
            int l, t, r, b, k;
            if (Build.VERSION.SDK_INT >= 30) {
                Insets s = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                l = s.left; t = s.top; r = s.right; b = s.bottom;
                k = i.getInsets(WindowInsets.Type.ime()).bottom;
            } else {
                l = i.getSystemWindowInsetLeft(); t = i.getSystemWindowInsetTop(); r = i.getSystemWindowInsetRight();
                b = i.getStableInsetBottom();
                k = i.getSystemWindowInsetBottom() > b ? i.getSystemWindowInsetBottom() : 0;
            }
            Bridge.event("insets", l + "," + t + "," + r + "," + b + "," + k);
            return i;
        });
        // Opened from the recent ones, it comes with the link of the other time.
        Intent from = getIntent();
        if (from != null && (from.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) link(from);
        watchNetwork();
        // Newer Androids don't send «back» as a key: without this they'd close the app, and its music.
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, () -> Bridge.event("return", ""));
        }
    }

    @Override
    public void onBackPressed() {
        Bridge.event("return", "");
    }

    /** As many pictures a second as the screen gives, only while a finger is on it: the rest of
     * the time the screen goes as slow as it likes, which is most of the battery. */
    void fast(boolean on) {
        quick = on;
        if (Build.VERSION.SDK_INT < 31 || surface == null || !surface.isValid()) return;
        // Asked of the surface and only if the screen can do it without a blink. Asking the
        // window lays all of it out again, and the screen stops just as the finger moves.
        float best = 60;
        if (on) {
            android.view.Display d = getDisplay();
            if (d == null) return;
            android.view.Display.Mode is = d.getMode();
            for (android.view.Display.Mode m : d.getSupportedModes()) {
                if (m.getPhysicalWidth() == is.getPhysicalWidth()) best = Math.max(best, m.getRefreshRate());
            }
        }
        surface.setFrameRate(best, android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT, android.view.Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS);
    }

    private android.view.Surface surface;
    private boolean quick;

    @Override
    public void surfaceCreated(android.view.SurfaceHolder h) {
        surface = h.getSurface();
        super.surfaceCreated(h);
        fast(quick);
    }

    @Override
    public void surfaceDestroyed(android.view.SurfaceHolder h) {
        surface = null;
        super.surfaceDestroyed(h);
    }

    /** What network there is: none, one that's paid by the amount, or one that isn't. */
    private void watchNetwork() {
        android.net.ConnectivityManager m = getSystemService(android.net.ConnectivityManager.class);
        try {
            m.registerDefaultNetworkCallback(new android.net.ConnectivityManager.NetworkCallback() {
                private String last;

                private void say(String is) {
                    if (!is.equals(last)) Bridge.event("net", is);
                    last = is;
                }

                @Override
                public void onCapabilitiesChanged(android.net.Network n, android.net.NetworkCapabilities c) {
                    boolean free = c.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                        || Build.VERSION.SDK_INT >= 30 && c.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED);
                    say(free ? "free" : "paid");
                }

                @Override
                public void onLost(android.net.Network n) {
                    say("");
                }
            });
            if (m.getActiveNetwork() == null) Bridge.event("net", "");
        } catch (RuntimeException e) {
            android.util.Log.w("RustifYT", "network", e);
        }
    }

    void bars(boolean on) {
        if (Build.VERSION.SDK_INT < 30) return;
        WindowInsetsController c = getWindow().getInsetsController();
        if (c == null) return;
        c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        if (on) c.show(WindowInsets.Type.systemBars());
        else c.hide(WindowInsets.Type.systemBars());
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        link(i);
    }

    private void link(Intent i) {
        if (i == null) return;
        String at = Intent.ACTION_SEND.equals(i.getAction()) ? i.getStringExtra(Intent.EXTRA_TEXT)
            : Intent.ACTION_VIEW.equals(i.getAction()) ? i.getDataString() : null;
        // Only the app's own shortcuts and links of the two services are taken.
        if (at != null && at.length() < 4000) Bridge.event("link", at);
        i.setAction(Intent.ACTION_MAIN);
    }

    void listen(String language) {
        words = language;
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) Voice.start(this, language);
        else requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, HEAR);
    }

    void askForMusic() {
        String p = Build.VERSION.SDK_INT >= 33 ? Manifest.permission.READ_MEDIA_AUDIO : Manifest.permission.READ_EXTERNAL_STORAGE;
        if (checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED) Bridge.event("music", "1");
        else requestPermissions(new String[] {p}, MUSIC);
    }

    /** The controls outside the app need it. Asked once, with the first song. */
    void askToTell() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            && !getPreferences(0).getBoolean("told", false)) {
            getPreferences(0).edit().putBoolean("told", true).apply();
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, TELL);
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] what, int[] given) {
        boolean yes = given.length > 0 && given[0] == PackageManager.PERMISSION_GRANTED;
        if (code == HEAR) {
            if (yes) Voice.start(this, words);
            else Bridge.event("voice", "no");
        } else if (code == MUSIC) {
            Bridge.event("music", yes ? "1" : "");
        } else if (code == TELL) {
            if (yes) PlayService.again();
        } else if (code == HEADSET) {
            Bridge.event("headset", yes ? "1" : "");
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code == LOGIN) {
            String cookie = LoginActivity.found;
            LoginActivity.found = null;
            Bridge.event("cookie", cookie == null ? "" : cookie);
        } else if (code == PAIR) {
            Bridge.event("headset", "1");
        } else if (code == PHOTO) {
            Uri at = result == RESULT_OK && data != null ? data.getData() : null;
            if (at == null) {
                Bridge.event("photo", "");
                return;
            }
            new Thread(() -> {
                File out = new File(getCacheDir(), "photo");
                try (InputStream in = getContentResolver().openInputStream(at); OutputStream to = new FileOutputStream(out)) {
                    byte[] some = new byte[65536];
                    int n, all = 0;
                    while ((n = in.read(some)) > 0 && (all += n) < 40_000_000) to.write(some, 0, n);
                    Bridge.event("photo", out.getAbsolutePath());
                } catch (Exception e) {
                    Bridge.event("photo", "");
                }
            }).start();
        }
    }

    @Override
    protected void onUserLeaveHint() {
        super.onUserLeaveHint();
        if (autoSmall && Build.VERSION.SDK_INT < 31) Bridge.call("small", "now");
    }

    @Override
    public void onPictureInPictureModeChanged(boolean small, Configuration c) {
        super.onPictureInPictureModeChanged(small, c);
        Bridge.event("small", small ? "1" : "");
    }

    private final BroadcastReceiver battery = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            battery();
        }
    };

    /** "1" while the system saves battery, "2" when a fifth is left and it isn't charging. */
    void battery() {
        android.os.BatteryManager m = getSystemService(android.os.BatteryManager.class);
        int left = m.getIntProperty(android.os.BatteryManager.BATTERY_PROPERTY_CAPACITY);
        boolean out = left > 0 && left <= 20 && !m.isCharging();
        Bridge.event("saver", out ? "2" : getSystemService(android.os.PowerManager.class).isPowerSaveMode() ? "1" : "");
    }

    @Override
    protected void onStop() {
        super.onStop();
        unregisterReceiver(battery);
        Voice.stop();
        Bridge.event("away", "1");
    }

    @Override
    protected void onResume() {
        super.onResume();
        Update.resume(getApplicationContext());
    }

    @Override
    protected void onStart() {
        super.onStart();
        Bridge.event("away", "");
        // «It's up to date» has nothing more to say once the app is open.
        getSystemService(android.app.NotificationManager.class).cancel(7);
        android.content.IntentFilter f = new android.content.IntentFilter(Intent.ACTION_BATTERY_CHANGED);
        f.addAction(android.os.PowerManager.ACTION_POWER_SAVE_MODE_CHANGED);
        registerReceiver(battery, f);
        battery();
    }

    @Override
    protected void onDestroy() {
        // The program can only start once in each process, so they end together.
        Bridge.event("bye", "");
        stopService(new Intent(this, PlayService.class));
        // It stays on the home screen with the last song, and its buttons open the app.
        PlayService.rest(this);
        android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }
}
