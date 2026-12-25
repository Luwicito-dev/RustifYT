package app.rustifyt;

import android.Manifest;
import android.app.Activity;
import android.bluetooth.BluetoothA2dp;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothCodecConfig;
import android.bluetooth.BluetoothCodecStatus;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothManager;
import android.bluetooth.BluetoothProfile;
import android.companion.AssociationRequest;
import android.companion.BluetoothDeviceFilter;
import android.companion.CompanionDeviceManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.IntentSender;
import android.content.pm.PackageManager;
import android.os.Build;
import android.provider.Settings;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * How the sound goes to the wireless headphones. Android tells it to any app, but only lets the
 * one that the person linked with those headphones change it: that's a question of Android's own.
 */
final class Codec {
    private static final String CHANGED = "android.bluetooth.a2dp.profile.action.CODEC_CONFIG_CHANGED";
    private static BluetoothA2dp a2dp;
    private static BluetoothDevice device;
    private static BluetoothCodecStatus status;
    /** "best", "steady" or "" for what Android decides. */
    private static String mode = "";
    private static String tried = "";
    private static boolean started;

    static boolean allowed(Context c) {
        return Build.VERSION.SDK_INT < 31 || c.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED;
    }

    /** Begins to watch, if it may. */
    static void start(MainActivity a, String how) {
        mode = how;
        tried = "";
        if (!allowed(a)) {
            tell("ask");
            return;
        }
        if (started) {
            look(a);
            return;
        }
        BluetoothManager m = a.getSystemService(BluetoothManager.class);
        BluetoothAdapter b = m == null ? null : m.getAdapter();
        if (b == null) {
            tell("none");
            return;
        }
        started = true;
        IntentFilter f = new IntentFilter(CHANGED);
        f.addAction(BluetoothA2dp.ACTION_CONNECTION_STATE_CHANGED);
        BroadcastReceiver r = new BroadcastReceiver() {
            @Override
            public void onReceive(Context c, Intent i) {
                if (CHANGED.equals(i.getAction())) {
                    BluetoothCodecStatus s = i.getParcelableExtra(BluetoothCodecStatus.EXTRA_CODEC_STATUS);
                    if (s != null) status = s;
                } else if (i.getIntExtra(BluetoothProfile.EXTRA_STATE, 0) != BluetoothProfile.STATE_CONNECTED) {
                    status = null;
                    tried = "";
                }
                look(a);
            }
        };
        if (Build.VERSION.SDK_INT >= 33) a.registerReceiver(r, f, Context.RECEIVER_EXPORTED);
        else a.registerReceiver(r, f);
        b.getProfileProxy(a, new BluetoothProfile.ServiceListener() {
            @Override
            public void onServiceConnected(int p, BluetoothProfile proxy) {
                a2dp = (BluetoothA2dp) proxy;
                look(a);
            }

            @Override
            public void onServiceDisconnected(int p) {
                a2dp = null;
            }
        }, BluetoothProfile.A2DP);
    }

    private static boolean linked(Context c) {
        CompanionDeviceManager m = c.getSystemService(CompanionDeviceManager.class);
        if (m == null || device == null) return false;
        for (String at : m.getAssociations()) if (at.equalsIgnoreCase(device.getAddress())) return true;
        return false;
    }

    /** Android's own window, where the person says that this app goes with these headphones. */
    static void link(Activity a) {
        CompanionDeviceManager m = a.getSystemService(CompanionDeviceManager.class);
        if (m == null || device == null) return;
        AssociationRequest r = new AssociationRequest.Builder()
            .addDeviceFilter(new BluetoothDeviceFilter.Builder().setAddress(device.getAddress()).build())
            .setSingleDevice(true).build();
        m.associate(r, new CompanionDeviceManager.Callback() {
            @Override
            public void onDeviceFound(IntentSender ask) {
                try {
                    a.startIntentSenderForResult(ask, MainActivity.PAIR, null, 0, 0, 0);
                } catch (IntentSender.SendIntentException ignored) {
                }
            }

            @Override
            public void onFailure(CharSequence why) {
                tell("hand");
            }
        }, Bridge.UI);
    }

    /** Where it's changed by hand. */
    static void open(Activity a) {
        boolean on = Settings.Global.getInt(a.getContentResolver(), Settings.Global.DEVELOPMENT_SETTINGS_ENABLED, 0) != 0;
        a.startActivity(new Intent(on ? Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS : Settings.ACTION_BLUETOOTH_SETTINGS));
    }

    static void look(Context c) {
        try {
            List<BluetoothDevice> on = a2dp == null ? null : a2dp.getConnectedDevices();
            device = on == null || on.isEmpty() ? null : on.get(0);
            if (device == null) {
                tell("off");
                return;
            }
            boolean linked = linked(c);
            try {
                BluetoothCodecStatus s = (BluetoothCodecStatus) BluetoothA2dp.class.getMethod("getCodecStatus", BluetoothDevice.class).invoke(a2dp, device);
                if (s != null) status = s;
            } catch (ReflectiveOperationException | RuntimeException ignored) {
                // Then what it last announced.
            }
            BluetoothCodecConfig best = best();
            boolean refused = false;
            if (linked && best != null && !mode.isEmpty()) {
                String want = device.getAddress() + mode + name(best);
                // Once for each connection: if the headphones say no, they aren't asked over and over.
                if (!want.equals(tried)) {
                    tried = want;
                    try {
                        BluetoothA2dp.class.getMethod("setCodecConfigPreference", BluetoothDevice.class, BluetoothCodecConfig.class).invoke(a2dp, device, best);
                    } catch (ReflectiveOperationException | RuntimeException e) {
                        refused = true;
                    }
                }
            }
            JSONObject o = new JSONObject().put("on", refused ? "hand" : linked ? "yes" : "link").put("who", String.valueOf(device.getName()));
            BluetoothCodecConfig now = status == null ? null : status.getCodecConfig();
            if (now != null) {
                o.put("name", name(now)).put("rate", rate(now.getSampleRate())).put("bits", bits(now.getBitsPerSample()));
                if (now.getCodecType() == BluetoothCodecConfig.SOURCE_CODEC_TYPE_LDAC) {
                    long q = now.getCodecSpecific1();
                    o.put("kbps", q == 1000 ? 990 : q == 1001 ? 660 : q == 1002 ? 330 : 0);
                }
            }
            if (best != null) o.put("best", name(best));
            Bridge.event("codec", o.toString());
        } catch (JSONException | SecurityException e) {
            tell("hand");
        }
    }

    private static void tell(String on) {
        Bridge.event("codec", "{\"on\":\"" + on + "\"}");
    }

    /** The best of what both the phone and the headphones know. */
    private static BluetoothCodecConfig best() {
        if (status == null) return null;
        BluetoothCodecConfig best = null;
        for (BluetoothCodecConfig c : status.getCodecsSelectableCapabilities()) {
            if (best == null || worth(name(c)) > worth(name(best))) best = c;
        }
        if (best == null || Build.VERSION.SDK_INT < 33) return null;
        // Songs come at 44.1 or 48 kHz: carrying them at more would only spread the same bits thinner.
        int rates = best.getSampleRate(), depths = best.getBitsPerSample();
        int rate = (rates & BluetoothCodecConfig.SAMPLE_RATE_48000) != 0 ? BluetoothCodecConfig.SAMPLE_RATE_48000 : Integer.lowestOneBit(rates);
        BluetoothCodecConfig.Builder b = new BluetoothCodecConfig.Builder()
            .setCodecType(best.getCodecType())
            .setCodecPriority(BluetoothCodecConfig.CODEC_PRIORITY_HIGHEST)
            .setSampleRate(rate)
            .setBitsPerSample((depths & BluetoothCodecConfig.BITS_PER_SAMPLE_24) != 0 ? BluetoothCodecConfig.BITS_PER_SAMPLE_24 : Integer.highestOneBit(depths))
            .setChannelMode(BluetoothCodecConfig.CHANNEL_MODE_STEREO);
        // LDAC: all it can, or as much as the signal lets it.
        if (best.getCodecType() == BluetoothCodecConfig.SOURCE_CODEC_TYPE_LDAC) b.setCodecSpecific1(mode.equals("steady") ? 1003 : 1000);
        return b.build();
    }

    private static int worth(String name) {
        String n = name.toLowerCase(Locale.ROOT).replace(" ", "");
        String[] order = {"sbc", "opus", "aac", "ssc", "aptx", "aptxadaptive", "lhdc", "aptxhd", "lhdcv3", "ldac", "lhdcv5"};
        int best = -1;
        for (int i = 0; i < order.length; i++) {
            if (n.contains(order[i]) && (best < 0 || order[i].length() > order[best].length())) best = i;
        }
        return best;
    }

    private static final Pattern NAMED = Pattern.compile("codecName:([^,}]+)");

    /** The makers add codecs of their own, that only this text names. */
    private static String name(BluetoothCodecConfig c) {
        switch (c.getCodecType()) {
            case BluetoothCodecConfig.SOURCE_CODEC_TYPE_SBC: return "SBC";
            case BluetoothCodecConfig.SOURCE_CODEC_TYPE_AAC: return "AAC";
            case BluetoothCodecConfig.SOURCE_CODEC_TYPE_APTX: return "aptX";
            case BluetoothCodecConfig.SOURCE_CODEC_TYPE_APTX_HD: return "aptX HD";
            case BluetoothCodecConfig.SOURCE_CODEC_TYPE_LDAC: return "LDAC";
            default:
        }
        Matcher m = NAMED.matcher(c.toString());
        return m.find() ? m.group(1).trim() : "?";
    }

    private static int rate(int r) {
        switch (r) {
            case BluetoothCodecConfig.SAMPLE_RATE_44100: return 44100;
            case BluetoothCodecConfig.SAMPLE_RATE_48000: return 48000;
            case BluetoothCodecConfig.SAMPLE_RATE_88200: return 88200;
            case BluetoothCodecConfig.SAMPLE_RATE_96000: return 96000;
            case BluetoothCodecConfig.SAMPLE_RATE_176400: return 176400;
            case BluetoothCodecConfig.SAMPLE_RATE_192000: return 192000;
            default: return 0;
        }
    }

    private static int bits(int b) {
        return b == BluetoothCodecConfig.BITS_PER_SAMPLE_16 ? 16 : b == BluetoothCodecConfig.BITS_PER_SAMPLE_24 ? 24 : b == BluetoothCodecConfig.BITS_PER_SAMPLE_32 ? 32 : 0;
    }

    private Codec() {}
}
