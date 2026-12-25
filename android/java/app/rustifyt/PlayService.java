package app.rustifyt;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Bundle;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.SystemClock;
import org.json.JSONException;
import org.json.JSONObject;

/** Keeps the music going behind other apps, and its controls on the lock screen, the headset and the watch. */
public final class PlayService extends Service {
    private static final String CHANNEL = "playing";
    private static PlayService self;
    private static JSONObject now;
    private MediaSession session;
    private AudioManager audio;
    private AudioFocusRequest focus;
    private PowerManager.WakeLock wake;
    private boolean focused, resume, playing, front;
    private String shown = "";
    private Bitmap cover;
    /** The covers read last, with the ones that may come: turning the page doesn't wait for them. */
    private static final java.util.LinkedHashMap<String, Bitmap> READ = new java.util.LinkedHashMap<String, Bitmap>(8, 0.75f, true) {
        @Override protected boolean removeEldestEntry(java.util.Map.Entry<String, Bitmap> e) { return size() > 5; }
    };
    private static final java.util.concurrent.ExecutorService READER = java.util.concurrent.Executors.newSingleThreadExecutor();

    private static Bitmap read(String art) {
        if (art.isEmpty()) return null;
        synchronized (READ) {
            Bitmap b = READ.get(art);
            if (b != null) return b;
        }
        Bitmap b = BitmapFactory.decodeFile(art);
        if (b != null) synchronized (READ) { READ.put(art, b); }
        return b;
    }

    private static void ready(JSONObject o) {
        if (o == null) return;
        String art = o.optString("art");
        if (!art.isEmpty()) READER.execute(() -> read(art));
    }
    private String coverAt = "", told = "";
    /** When it was said where the song goes: it goes on from there. */
    private static long since;

    /** How everything was before something was pressed, and until when what's told as it was then
     * is late news: the card shows what was pressed at once, and doesn't go back for a moment. */
    private static final java.util.HashSet<String> before = new java.util.HashSet<>();
    private static long until;
    private static JSONObject late;
    private static final Runnable settle = () -> {
        until = 0;
        if (late == null) return;
        now = late;
        late = null;
        if (self != null) self.show();
    };

    private static String how(JSONObject o) {
        return o.optString("title") + "\n" + o.optString("by") + "\n" + o.optBoolean("playing") + o.optBoolean("loved") + o.optBoolean("adored") + o.optBoolean("shuffle") + o.optBoolean("magic");
    }

    private static final String[] SONG = {"title", "by", "album", "art", "long", "from", "loved", "adored"};

    private static JSONObject brief(JSONObject of) throws JSONException {
        JSONObject o = new JSONObject();
        for (String k : SONG) if (of.has(k)) o.put(k, of.get(k));
        return o;
    }

    /** Where the song goes, by the clock. */
    private static long at() {
        return now.optLong("at") + (now.optBoolean("playing") && !now.optBoolean("loading") ? SystemClock.elapsedRealtime() - since : 0);
    }

    /** Does what was pressed, and shows it already: the music follows. */
    private static void press(String what) {
        Bridge.event("media", what);
        if (now == null || self == null) return;
        String was = how(now);
        try {
            JSONObject o = new JSONObject(now.toString());
            o.put("at", at());
            boolean loved = o.optBoolean("loved");
            switch (what) {
                case "play":
                    o.put("playing", true);
                    break;
                case "pause":
                    o.put("playing", false).put("loading", false);
                    break;
                case "love":
                    o.put("loved", !loved).put("adored", false);
                    break;
                case "heart":
                    if (loved) o.put("adored", !o.optBoolean("adored"));
                    else o.put("loved", true);
                    break;
                case "magic": {
                    boolean mixed = o.optBoolean("shuffle"), magic = o.optBoolean("magic");
                    o.put("shuffle", !mixed || !magic).put("magic", mixed && !magic).put("picked", false);
                    break;
                }
                case "next": {
                    org.json.JSONArray next = o.optJSONArray("next");
                    JSONObject to = next == null ? null : next.optJSONObject(0);
                    if (to == null) return;
                    o.put("back", brief(o));
                    next.remove(0);
                    go(o, to);
                    break;
                }
                case "back": {
                    if (o.optLong("at") > 3000) {
                        o.put("at", 0);
                        break;
                    }
                    JSONObject to = o.optJSONObject("back");
                    if (to == null) return;
                    org.json.JSONArray next = new org.json.JSONArray().put(brief(o));
                    o.put("next", next).remove("back");
                    go(o, to);
                    break;
                }
                default:
                    if (!what.startsWith("seek")) return;
                    o.put("at", Long.parseLong(what.substring(4)));
            }
            now = o;
        } catch (JSONException | NumberFormatException e) {
            return;
        }
        since = SystemClock.elapsedRealtime();
        if (!was.equals(how(now))) {
            // Pressed twice in a row, neither of the ones before may come back.
            if (since >= until) before.clear();
            before.add(was);
            before.remove(how(now));
            late = null;
            until = since + 1500;
            Bridge.UI.removeCallbacks(settle);
            Bridge.UI.postDelayed(settle, 1500);
        }
        self.show();
    }

    private static void go(JSONObject o, JSONObject to) throws JSONException {
        for (String k : SONG) if (to.has(k)) o.put(k, to.get(k));
        o.put("at", 0).put("loading", true).put("playing", true).put("picked", false);
    }

    /** The song and how it goes. */
    static void say(MainActivity a, String with) {
        try {
            JSONObject o = new JSONObject(with);
            if (SystemClock.elapsedRealtime() < until && before.contains(how(o))) {
                late = o;
                return;
            }
            late = null;
            now = o;
            since = SystemClock.elapsedRealtime();
        } catch (JSONException e) {
            return;
        }
        if (self != null) {
            self.show();
        } else if (a != null && now.optBoolean("playing")) {
            a.askToTell();
            try {
                a.startForegroundService(new Intent(a, PlayService.class));
            } catch (RuntimeException e) {
                // Behind other apps Android may not allow it: it starts when the app is opened.
                android.util.Log.w("RustifYT", "service", e);
            }
        }
    }

    /** There was nothing to go on with: the widget opens the app from now on. */
    static void stuck() {
        if (Bridge.main != null) return;
        if (self != null) {
            self.stopForeground(STOP_FOREGROUND_REMOVE);
            Widget.asleep(self);
            self.stopSelf();
        }
        // The next time begins from nothing.
        Bridge.UI.postDelayed(() -> {
            if (Bridge.main == null) android.os.Process.killProcess(android.os.Process.myPid());
        }, 600);
    }

    /** It may be seen now, and what was said before wasn't. */
    static void again() {
        if (self == null || now == null) return;
        self.shown = "";
        self.show();
    }

    static boolean tell(Context c) {
        if (now == null || self == null) return false;
        Widget.show(c, self.song());
        return true;
    }

    /** The app is closing: the widget keeps the song, to go on with it. */
    static void rest(Context c) {
        if (now == null) return;
        Widget.Song s = new Widget.Song();
        s.title = now.optString("title");
        s.by = now.optString("by");
        s.from = now.optString("from");
        s.cover = self == null ? null : self.cover;
        s.liked = now.optBoolean("loved");
        s.loved = now.optBoolean("adored");
        Widget.show(c, s);
    }

    private Widget.Song song() {
        Widget.Song s = new Widget.Song();
        s.title = now.optString("title");
        s.by = now.optString("by");
        s.from = now.optString("from");
        s.cover = cover;
        s.playing = playing;
        s.liked = now.optBoolean("loved");
        s.loved = now.optBoolean("adored");
        return s;
    }

    /** Only where it goes, that changes much more often. */
    static void place(String ms) {
        if (now == null || self == null || SystemClock.elapsedRealtime() < until) return;
        try {
            now.put("at", Long.parseLong(ms));
            since = SystemClock.elapsedRealtime();
        } catch (JSONException | NumberFormatException e) {
            return;
        }
        self.state();
    }

    @Override
    public void onCreate() {
        super.onCreate();
        self = this;
        audio = getSystemService(AudioManager.class);
        NotificationChannel c = new NotificationChannel(CHANNEL, "RustifYT", NotificationManager.IMPORTANCE_LOW);
        c.setShowBadge(false);
        c.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
        getSystemService(NotificationManager.class).createNotificationChannel(c);
        wake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "RustifYT:playing");
        wake.setReferenceCounted(false);
        AudioAttributes what = new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build();
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(what).setOnAudioFocusChangeListener(this::heard).build();
        session = new MediaSession(this, "RustifYT");
        session.setSessionActivity(open());
        session.setPlaybackToLocal(what);
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { press("play"); }
            @Override public void onPause() { resume = false; press("pause"); }
            @Override public void onStop() { resume = false; press("pause"); }
            @Override public void onSkipToNext() { press("next"); }
            @Override public void onSkipToPrevious() { press("back"); }
            @Override public void onSeekTo(long ms) { press("seek" + ms); }
            @Override public void onCustomAction(String a, Bundle b) { press(a); }
        });
        session.setActive(true);
        // Headphones that are taken off don't leave the music out loud.
        registerReceiver(unplugged, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
    }

    private final BroadcastReceiver unplugged = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            resume = false;
            press("pause");
        }
    };

    private void heard(int change) {
        switch (change) {
            case AudioManager.AUDIOFOCUS_LOSS:
                focused = false;
                resume = false;
                press("pause");
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                // A call: it goes on when that ends, if it was playing.
                resume = playing;
                focused = false;
                press("pause");
                break;
            case AudioManager.AUDIOFOCUS_GAIN:
                focused = true;
                if (resume) press("play");
                resume = false;
                break;
            default:
                // Android lowers it by itself while something short is said.
        }
    }

    /** Paused for a while: the system may put the app to sleep. The controls stay, and wake it. */
    private final Runnable idle = () -> {
        if (playing || !front) return;
        front = false;
        shown = "";
        stopForeground(STOP_FOREGROUND_DETACH);
    };

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        String press = i == null ? null : i.getStringExtra("press");
        JSONObject last = Bridge.alive() ? null : Widget.last(this);
        if (last != null && press != null && !last.optString("title").isEmpty()) {
            // Android closed the app while it rested. It starts again without its window, and
            // the song goes on where it was: whoever pressed wanted music, not the app. One closed
            // while it played still shows a pause, and there's nothing to pause.
            if (press.equals("pause")) press = "play";
            try {
                last.put("playing", !press.equals("heart")).put("loading", true);
            } catch (JSONException ignored) {
                // Then as it was.
            }
            now = last;
            since = SystemClock.elapsedRealtime();
            front = false;
            show();
            Bridge.rise(this, press);
            return START_NOT_STICKY;
        }
        if (!Bridge.alive()) {
            // Nobody pressed anything, or there's no song: the card goes.
            startForeground(1, new Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.wave).setContentTitle("RustifYT").setContentIntent(open()).build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            stopForeground(STOP_FOREGROUND_REMOVE);
            Widget.asleep(this);
            stopSelf();
            return START_NOT_STICKY;
        }
        // Whoever starts it this way has to be told each time that it is in front.
        front = false;
        if (press != null) press(press);
        if (!front) show();
        return START_NOT_STICKY;
    }

    private PendingIntent open() {
        return PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification.Action button(int icon, String name, String press, int code) {
        PendingIntent p = PendingIntent.getForegroundService(this, code, new Intent(this, PlayService.class).putExtra("press", press), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        return new Notification.Action.Builder(Icon.createWithResource(this, icon), name, p).build();
    }

    /** In order, shuffled, magic, or a song that magic itself brought. */
    private static int mix() {
        if (!now.optBoolean("shuffle")) return R.drawable.shuffle;
        if (!now.optBoolean("magic")) return R.drawable.shuffle_on;
        return now.optBoolean("picked") ? R.drawable.magic_pick : R.drawable.magic;
    }

    /** Since when it loads: only what takes long is said to be loading, or the button turns into
     * a wheel at every song. */
    private long loads;
    private final Runnable slow = () -> { if (now != null) state(); };

    private void state() {
        boolean loading = playing && now.optBoolean("loading");
        if (!loading) loads = 0;
        else if (loads == 0) {
            loads = SystemClock.elapsedRealtime();
            Bridge.UI.postDelayed(slow, 1600);
        }
        boolean waits = loading && SystemClock.elapsedRealtime() - loads > 1500;
        boolean loved = now.optBoolean("loved");
        long can = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP
            | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SEEK_TO;
        int is = playing ? waits ? PlaybackState.STATE_BUFFERING : PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        session.setPlaybackState(new PlaybackState.Builder()
            .setActions(can)
            .setState(is, now.optLong("at"), playing && !loading ? (float) now.optDouble("speed", 1) : 0, since)
            .addCustomAction(new PlaybackState.CustomAction.Builder("love", now.optString("love"), now.optBoolean("adored") ? R.drawable.heart_two : loved ? R.drawable.heart_on : R.drawable.heart).build())
            .addCustomAction(new PlaybackState.CustomAction.Builder("magic", now.optString("mix"), mix()).build())
            .build());
    }

    private void show() {
        if (now == null) now = new JSONObject();
        playing = now.optBoolean("playing");
        String title = now.optString("title"), by = now.optString("by"), art = now.optString("art");
        if (!art.equals(coverAt)) {
            Bitmap b = read(art);
            cover = b;
            // One that couldn't be read is tried again.
            coverAt = b == null ? "" : art;
        }
        if (playing) wake.acquire(6 * 60 * 60 * 1000L);
        else if (wake.isHeld()) wake.release();
        Bridge.UI.removeCallbacks(idle);
        if (!playing) Bridge.UI.postDelayed(idle, 30 * 60 * 1000L);
        // The picture goes whole to other programs: only when there's something new in it.
        String song = title + "\n" + by + "\n" + coverAt + now.optString("album") + now.optLong("long");
        if (!song.equals(told)) {
            told = song;
            describe(title, by);
        }
        state();
        String is = title + "\n" + by + "\n" + coverAt + playing + now.optString("from") + now.optBoolean("loved") + now.optBoolean("adored");
        if (!front || !is.equals(shown)) {
            shown = is;
            Widget.keep(this, now);
            card(title, by);
        }
        ready(now.optJSONObject("back"));
        org.json.JSONArray next = now.optJSONArray("next");
        if (next != null) ready(next.optJSONObject(0));
        // Only once it's in front: Android 15 denies the sound to who asks for it from behind,
        // and the music stopped as soon as it was asked for.
        if (playing && !focused) {
            focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
            if (!focused && Bridge.alive()) Bridge.event("media", "pause");
        }
    }

    private void describe(String title, String by) {
        MediaMetadata.Builder m = new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, by)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, now.optString("album"))
            .putLong(MediaMetadata.METADATA_KEY_DURATION, now.optLong("long"));
        if (cover != null) m.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover);
        session.setMetadata(m.build());
    }

    private void card(String title, String by) {
        Widget.show(this, song());
        Notification.Builder n = new Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.wave)
            .setContentTitle(title)
            .setContentText(by)
            .setLargeIcon(cover)
            .setContentIntent(open())
            .setOngoing(playing)
            .setShowWhen(false)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .addAction(button(R.drawable.back, now.optString("say_back"), "back", 1))
            .addAction(playing ? button(R.drawable.pause, now.optString("say_pause"), "pause", 2) : button(R.drawable.play, now.optString("say_play"), "play", 3))
            .addAction(button(R.drawable.next, now.optString("say_next"), "next", 4))
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0, 1, 2));
        // Without this Android would wait ten seconds to show it.
        if (android.os.Build.VERSION.SDK_INT >= 31) n.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        try {
            startForeground(1, n.build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            front = true;
        } catch (RuntimeException e) {
            // After resting for long, only what the person presses may bring it back to the front.
            android.util.Log.w("RustifYT", "front", e);
            getSystemService(NotificationManager.class).notify(1, n.build());
        }
    }

    @Override
    public void onDestroy() {
        self = null;
        Bridge.UI.removeCallbacks(idle);
        Bridge.UI.removeCallbacks(slow);
        unregisterReceiver(unplugged);
        audio.abandonAudioFocusRequest(focus);
        session.release();
        if (wake.isHeld()) wake.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }
}
