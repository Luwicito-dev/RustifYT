package app.rustifyt;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.CookieManager;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

/** Google's own page to sign in to YouTube Music. Only the session comes out of it. */
public final class LoginActivity extends Activity {
    static String found;
    private static final String HOME = "https://music.youtube.com/";
    private static final String START = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
    private WebView web;
    private boolean linking;

    /** The session this device's page holds, if it's anybody's. */
    private static String session() {
        String all = CookieManager.getInstance().getCookie(HOME);
        return all != null && all.contains("SAPISID=") ? all : null;
    }

    @SuppressLint("SetJavaScriptEnabled")
    private static void ready(WebView web) {
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        CookieManager.getInstance().setAcceptCookie(true);
    }

    /** A new session for who already signed in here, with nothing to see. Says nothing if Google wants them to. */
    static void renew(Activity a) {
        String known = CookieManager.getInstance().getCookie("https://accounts.google.com/");
        if (known == null || !known.contains("SID=")) {
            Bridge.event("renewed", "");
            return;
        }
        android.os.Handler later = new android.os.Handler(android.os.Looper.getMainLooper());
        WebView w = new WebView(a.getApplicationContext());
        boolean[] told = new boolean[2];
        Runnable tell = () -> {
            if (told[0]) return;
            told[0] = true;
            String all = told[1] ? session() : null;
            CookieManager.getInstance().flush();
            w.stopLoading();
            w.destroy();
            Bridge.event("renewed", all == null ? "" : all);
        };
        ready(w);
        w.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                return !"https".equals(r.getUrl().getScheme());
            }

            @Override
            public void onPageStarted(WebView v, String url, android.graphics.Bitmap icon) {
                if (!url.startsWith(HOME) || told[1]) return;
                told[1] = true;
                later.postDelayed(tell, 4000);
            }

            @Override
            public void onPageFinished(WebView v, String url) {
                if (url.startsWith(HOME)) later.post(tell);
            }
        });
        later.postDelayed(tell, 25000);
        w.loadUrl(START);
    }

    /** Google let them in: YouTube Music's own page isn't for them to see. */
    private void link() {
        if (linking || found != null) return;
        linking = true;
        android.widget.FrameLayout box = new android.widget.FrameLayout(this);
        box.setBackgroundColor(0xff17132a);
        android.widget.ProgressBar wheel = new android.widget.ProgressBar(this);
        box.addView(wheel, new android.widget.FrameLayout.LayoutParams(-2, -2, android.view.Gravity.CENTER));
        addContentView(box, new android.view.ViewGroup.LayoutParams(-1, -1));
        web.postDelayed(this::take, 4000);
    }

    /** Takes the session and goes back to the app. */
    private void take() {
        if (found != null || isFinishing() || isDestroyed()) return;
        found = session();
        CookieManager.getInstance().flush();
        finish();
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        found = null;
        web = new WebView(this);
        web.setBackgroundColor(0xff17132a);
        ready(web);
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                return !"https".equals(r.getUrl().getScheme());
            }

            @Override
            public void onPageStarted(WebView v, String url, android.graphics.Bitmap icon) {
                if (url.startsWith(HOME) && session() != null) link();
            }

            @Override
            public void onPageFinished(WebView v, String url) {
                if (url.startsWith(HOME) && session() != null) take();
            }
        });
        setContentView(web);
        web.setOnApplyWindowInsetsListener((View v, WindowInsets i) -> {
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets b = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout());
                v.setPadding(b.left, b.top, b.right, b.bottom);
            }
            return i;
        });
        if (getIntent().getBooleanExtra("other", false)) {
            // Google would let the same account in without asking: it forgets it first.
            CookieManager.getInstance().removeAllCookies(gone -> {
                if (!isDestroyed()) web.loadUrl(START);
            });
        } else {
            web.loadUrl(START);
        }
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::onBackPressed);
        }
    }

    @Override
    public void onBackPressed() {
        if (linking) take();
        else if (web.canGoBack()) web.goBack();
        else finish();
    }

    @Override
    protected void onDestroy() {
        web.destroy();
        super.onDestroy();
    }
}
