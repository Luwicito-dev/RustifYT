package app.rustifyt;

import android.app.Activity;
import android.app.PictureInPictureParams;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.util.Rational;

/** All that the program in Rust and Android say to each other: a name and a text. */
public final class Bridge {
    static MainActivity main;
    static final Handler UI = new Handler(Looper.getMainLooper());

    static native void event(String what, String with);
    static native void context(Context app);
    /** Music without the window: a button of the widget started the app only for that. */
    private static boolean alone;

    /** There is somebody to move the music. */
    static boolean alive() {
        return main != null || alone;
    }

    /** Read by the program before anything else. */
    static void begin(Context c) {
        try {
            android.system.Os.setenv("XDG_DATA_HOME", c.getFilesDir().getAbsolutePath(), true);
            android.system.Os.setenv("HOME", c.getFilesDir().getAbsolutePath(), true);
            android.system.Os.setenv("TMPDIR", c.getCacheDir().getAbsolutePath(), true);
            android.system.Os.setenv("RUSTIFYT_MUSIC", android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_MUSIC).getAbsolutePath(), true);
            android.system.Os.setenv("RUSTIFYT_NAME", Build.MANUFACTURER + " " + Build.MODEL, true);
            android.system.Os.setenv("TZ", java.util.TimeZone.getDefault().getID(), true);
            android.system.Os.setenv("LANG", java.util.Locale.getDefault().toLanguageTag(), true);
        } catch (android.system.ErrnoException ignored) {
            // Then with what there is.
        }
        System.loadLibrary("rustifyt");
    }

    private static boolean watching;
    private static String net;

    private static synchronized void network(String is) {
        if (!is.equals(net)) event("net", is);
        net = is;
    }

    private static String kind(android.net.NetworkCapabilities c) {
        if (c == null) return "";
        boolean free = c.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            || Build.VERSION.SDK_INT >= 30 && c.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED);
        return free ? "free" : "paid";
    }

    /** What network there is: none, one that's paid by the amount, or one that isn't. Also when
     * the music goes without a window, and known before anything is asked of it. */
    static void watch(Context c) {
        if (watching) return;
        android.net.ConnectivityManager m = c.getApplicationContext().getSystemService(android.net.ConnectivityManager.class);
        try {
            network(kind(m.getNetworkCapabilities(m.getActiveNetwork())));
            m.registerDefaultNetworkCallback(new android.net.ConnectivityManager.NetworkCallback() {
                @Override
                public void onCapabilitiesChanged(android.net.Network n, android.net.NetworkCapabilities now) {
                    network(kind(now));
                }

                @Override
                public void onLost(android.net.Network n) {
                    network("");
                }
            });
            watching = true;
        } catch (RuntimeException e) {
            android.util.Log.w("RustifYT", "network", e);
        }
    }

    /** Starts the program with no window, to do what was pressed with the last song there was. */
    static void rise(Context c, String press) {
        alone = true;
        begin(c);
        context(c.getApplicationContext());
        watch(c);
        event("awaken", press);
    }
    static native String qr(byte[] seen, int width, int height, int stride);

    /** What Rust asks for. Comes from any thread. */
    static String call(String what, String with) {
        final MainActivity a = main;
        if (a == null) {
            if (what.equals("media")) UI.post(() -> PlayService.say(null, with));
            else if (what.equals("place")) UI.post(() -> PlayService.place(with));
            else if (what.equals("asleep")) UI.post(PlayService::stuck);
            return null;
        }
        switch (what) {
            case "paste": {
                final String[] out = new String[1];
                java.util.concurrent.CountDownLatch done = new java.util.concurrent.CountDownLatch(1);
                UI.post(() -> {
                    try {
                        ClipData clip = a.getSystemService(ClipboardManager.class).getPrimaryClip();
                        if (clip != null && clip.getItemCount() > 0) {
                            out[0] = String.valueOf(clip.getItemAt(0).coerceToText(a));
                        }
                    } catch (RuntimeException ignored) {
                    }
                    done.countDown();
                });
                try {
                    done.await(400, java.util.concurrent.TimeUnit.MILLISECONDS);
                } catch (InterruptedException ignored) {
                }
                return out[0];
            }
            case "can_hear":
                return Voice.available(a) ? "1" : "";
            default:
                UI.post(() -> {
                    try {
                        act(a, what, with);
                    } catch (RuntimeException e) {
                        android.util.Log.w("RustifYT", what, e);
                    }
                });
                return null;
        }
    }

    private static void act(MainActivity a, String what, String with) {
        switch (what) {
            case "copy":
                a.getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("RustifYT", with));
                break;
            case "open":
                a.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(with)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                break;
            case "share": {
                Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, with);
                a.startActivity(Intent.createChooser(send, null));
                break;
            }
            case "keyboard":
                a.keys.show(!with.isEmpty());
                break;
            case "typed":
                a.keys.typed(with);
                break;
            case "buzz":
                buzz(a);
                break;
            case "media":
                PlayService.say(a, with);
                break;
            case "place":
                PlayService.place(with);
                break;
            case "scan":
                a.startActivity(new Intent(a, ScanActivity.class));
                break;
            case "youtube":
                a.startActivityForResult(new Intent(a, LoginActivity.class), MainActivity.LOGIN);
                break;
            case "youtube-other":
                a.startActivityForResult(new Intent(a, LoginActivity.class).putExtra("other", true), MainActivity.LOGIN);
                break;
            case "renew":
                LoginActivity.renew(a);
                break;
            case "fast":
                a.fast(!with.isEmpty());
                break;
            case "install":
                Update.install(a, with);
                break;
            case "widget": {
                android.appwidget.AppWidgetManager w = a.getSystemService(android.appwidget.AppWidgetManager.class);
                if (w != null && w.isRequestPinAppWidgetSupported()) w.requestPinAppWidget(new android.content.ComponentName(a, Widget.class), null, null);
                break;
            }
            case "forget":
                android.webkit.CookieManager.getInstance().removeAllCookies(null);
                android.webkit.WebStorage.getInstance().deleteAllData();
                break;
            case "photo":
                a.startActivityForResult(new Intent(Intent.ACTION_GET_CONTENT).setType("image/*").addCategory(Intent.CATEGORY_OPENABLE), MainActivity.PHOTO);
                break;
            case "music":
                a.askForMusic();
                break;
            case "listen":
                a.listen(with);
                break;
            case "hush":
                Voice.stop();
                break;
            case "awake":
                if (with.isEmpty()) a.getWindow().clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                else a.getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                break;
            case "bars":
                a.bars(with.isEmpty());
                break;
            case "small": {
                if (!a.getPackageManager().hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) break;
                PictureInPictureParams.Builder p = new PictureInPictureParams.Builder().setAspectRatio(new Rational(1, 1));
                a.autoSmall = with.equals("auto");
                if (Build.VERSION.SDK_INT >= 31) p.setAutoEnterEnabled(a.autoSmall).setSeamlessResizeEnabled(true);
                a.setPictureInPictureParams(p.build());
                if (with.equals("now")) a.enterPictureInPictureMode(p.build());
                break;
            }
            case "codec":
                Codec.start(a, with);
                break;
            case "codec_ask":
                if (!Codec.allowed(a)) a.requestPermissions(new String[] {android.Manifest.permission.BLUETOOTH_CONNECT}, MainActivity.HEADSET);
                break;
            case "codec_link":
                Codec.link(a);
                break;
            case "codec_open":
                Codec.open(a);
                break;
            case "back":
                a.moveTaskToBack(true);
                break;
            case "quit":
                a.finishAndRemoveTask();
                break;
            default:
        }
    }

    private static void buzz(Activity a) {
        Vibrator v = (Vibrator) a.getSystemService(Context.VIBRATOR_SERVICE);
        if (v != null && v.hasVibrator()) v.vibrate(VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK));
    }

    private Bridge() {}
}
