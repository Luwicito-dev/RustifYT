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
    private String coverAt = "", told = "";
    /** When it was said where the song goes: it goes on from there. */
    private static long since;

    /** The song and how it goes. */
    static void say(MainActivity a, String with) {
        try {
            now = new JSONObject(with);
            since = SystemClock.elapsedRealtime();
        } catch (JSONException e) {
            return;
        }
        if (self != null) {
            self.show();
        } else if (now.optBoolean("playing")) {
            a.askToTell();
            try {
                a.startForegroundService(new Intent(a, PlayService.class));
            } catch (RuntimeException e) {
                // Behind other apps Android may not allow it: it starts when the app is opened.
                android.util.Log.w("RustifYT", "service", e);
            }
        }
    }

    /** It may be seen now, and what was said before wasn't. */
    static void again() {
        if (self == null || now == null) return;
        self.shown = "";
        self.show();
    }

    static boolean tell(Context c) {
        if (now == null || self == null) return false;
        Widget.show(c, self.song(true));
        return true;
    }

    /** The app is closing: the widget keeps the song, to open it again. */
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

    private Widget.Song song(boolean running) {
        Widget.Song s = new Widget.Song();
        s.title = now.optString("title");
        s.by = now.optString("by");
        s.from = now.optString("from");
        s.cover = cover;
        s.playing = playing;
        s.running = running;
        s.liked = now.optBoolean("loved");
        s.loved = now.optBoolean("adored");
        return s;
    }

    /** Only where it goes, that changes much more often. */
    static void place(String ms) {
        if (now == null || self == null) return;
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
            @Override public void onPlay() { Bridge.event("media", "play"); }
            @Override public void onPause() { resume = false; Bridge.event("media", "pause"); }
            @Override public void onStop() { resume = false; Bridge.event("media", "pause"); }
            @Override public void onSkipToNext() { Bridge.event("media", "next"); }
            @Override public void onSkipToPrevious() { Bridge.event("media", "back"); }
            @Override public void onSeekTo(long ms) { Bridge.event("media", "seek" + ms); }
            @Override public void onCustomAction(String a, Bundle b) { Bridge.event("media", a); }
        });
        session.setActive(true);
        // Headphones that are taken off don't leave the music out loud.
        registerReceiver(unplugged, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
    }

    private final BroadcastReceiver unplugged = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            resume = false;
            Bridge.event("media", "pause");
        }
    };

    private void heard(int change) {
        switch (change) {
            case AudioManager.AUDIOFOCUS_LOSS:
                focused = false;
                resume = false;
                Bridge.event("media", "pause");
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                // A call: it goes on when that ends, if it was playing.
                resume = playing;
                focused = false;
                Bridge.event("media", "pause");
                break;
            case AudioManager.AUDIOFOCUS_GAIN:
                focused = true;
                if (resume) Bridge.event("media", "play");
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
        if (Bridge.main == null) {
            // Android closed the app while it rested and only this is left: there's no music to
            // move. The card goes, and the widget opens the app.
            startForeground(1, new Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.wave).setContentTitle("RustifYT").setContentIntent(open()).build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            stopForeground(STOP_FOREGROUND_REMOVE);
            Widget.asleep(this);
            stopSelf();
            return START_NOT_STICKY;
        }
        if (press != null) Bridge.event("media", press);
        // Whoever starts it this way has to be told each time that it is in front.
        front = false;
        show();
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

    private void state() {
        boolean loved = now.optBoolean("loved");
        long can = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP
            | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SEEK_TO;
        int is = playing ? now.optBoolean("loading") ? PlaybackState.STATE_BUFFERING : PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        session.setPlaybackState(new PlaybackState.Builder()
            .setActions(can)
            .setState(is, now.optLong("at"), playing ? (float) now.optDouble("speed", 1) : 0, since)
            .addCustomAction(new PlaybackState.CustomAction.Builder("love", now.optString("love"), now.optBoolean("adored") ? R.drawable.heart_two : loved ? R.drawable.heart_on : R.drawable.heart).build())
            .addCustomAction(new PlaybackState.CustomAction.Builder("magic", now.optString("mix"), mix()).build())
            .build());
    }

    private void show() {
        if (now == null) now = new JSONObject();
        playing = now.optBoolean("playing");
        String title = now.optString("title"), by = now.optString("by"), art = now.optString("art");
        if (!art.equals(coverAt)) {
            Bitmap b = art.isEmpty() ? null : BitmapFactory.decodeFile(art);
            cover = b;
            // One that couldn't be read is tried again.
            coverAt = b == null ? "" : art;
        }
        if (playing && !focused) {
            focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
            if (!focused) Bridge.event("media", "pause");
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
        if (front && is.equals(shown)) return;
        shown = is;
        Widget.keep(this, now);
        card(title, by);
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
        Widget.show(this, song(true));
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
