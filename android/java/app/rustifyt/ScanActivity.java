package app.rustifyt;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.media.Image;
import android.media.ImageReader;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.nio.ByteBuffer;
import java.util.Arrays;

/** The camera, only while it looks for the square code of the computer. It closes as soon as
 * it reads it, or when the person leaves. */
public final class ScanActivity extends Activity implements TextureView.SurfaceTextureListener {
    private static final int ASK = 1, WIDE = 1280, TALL = 720;
    private TextureView view;
    private HandlerThread thread;
    private Handler worker;
    private CameraDevice camera;
    private ImageReader frames;
    private volatile boolean done;
    private boolean opening, away = true;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (Bridge.main == null) {
            // Android brought back only this screen, without the app that reads.
            finish();
            return;
        }
        float d = getResources().getDisplayMetrics().density;
        FrameLayout all = new FrameLayout(this);
        all.setBackgroundColor(0xFF000000);
        view = new TextureView(this);
        int w = getResources().getDisplayMetrics().widthPixels;
        all.addView(view, new FrameLayout.LayoutParams(w, w * WIDE / TALL, Gravity.CENTER));
        TextView say = new TextView(this);
        say.setText("Apunta al código QR de tu PC");
        say.setTextColor(0xFFFFFFFF);
        say.setTextSize(18);
        say.setGravity(Gravity.CENTER);
        say.setShadowLayer(8, 0, 0, 0xFF000000);
        say.setPadding(0, (int) (48 * d), 0, 0);
        all.addView(say, new FrameLayout.LayoutParams(-1, -2, Gravity.TOP));
        setContentView(all);
        view.setSurfaceTextureListener(this);
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) requestPermissions(new String[] {Manifest.permission.CAMERA}, ASK);
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] what, int[] said) {
        if (said.length > 0 && said[0] == PackageManager.PERMISSION_GRANTED) open();
        else {
            Toast.makeText(this, "Sin la cámara, escribe los 8 números a mano", Toast.LENGTH_LONG).show();
            finish();
        }
    }

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture t, int w, int h) {
        open();
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture t, int w, int h) {
    }

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture t) {
        return true;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture t) {
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (view == null) return;
        away = false;
        thread = new HandlerThread("qr");
        thread.start();
        worker = new Handler(thread.getLooper());
        open();
    }

    @Override
    protected void onPause() {
        away = true;
        if (camera != null) camera.close();
        camera = null;
        if (frames != null) frames.close();
        frames = null;
        if (thread != null) thread.quitSafely();
        super.onPause();
    }

    private ImageReader reader() {
        ImageReader r = ImageReader.newInstance(WIDE, TALL, ImageFormat.YUV_420_888, 2);
        r.setOnImageAvailableListener(this::look, worker);
        return r;
    }

    private void open() {
        if (away || opening || camera != null || worker == null || !view.isAvailable() || checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) return;
        try {
            CameraManager cameras = getSystemService(CameraManager.class);
            String back = null;
            for (String id : cameras.getCameraIdList()) {
                Integer faces = cameras.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
                if (back == null) back = id;
                // The first one that looks back is the main lens: the ones after it may not focus up close.
                if (faces != null && faces == CameraCharacteristics.LENS_FACING_BACK) {
                    back = id;
                    break;
                }
            }
            if (frames == null) frames = reader();
            opening = true;
            cameras.openCamera(back, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice c) {
                    opening = false;
                    if (away) {
                        // It was left while the camera was opening: it would stay on.
                        c.close();
                        return;
                    }
                    camera = c;
                    if (frames == null) frames = reader();
                    start(c);
                }

                @Override
                public void onDisconnected(CameraDevice c) {
                    opening = false;
                    c.close();
                }

                @Override
                public void onError(CameraDevice c, int error) {
                    opening = false;
                    c.close();
                    finish();
                }
            }, new Handler(getMainLooper()));
        } catch (Exception e) {
            opening = false;
            android.util.Log.w("RustifYT", "camera", e);
            finish();
        }
    }

    private void start(CameraDevice c) {
        try {
            SurfaceTexture t = view.getSurfaceTexture();
            t.setDefaultBufferSize(WIDE, TALL);
            Surface shown = new Surface(t);
            CaptureRequest.Builder ask = c.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            ask.addTarget(shown);
            ask.addTarget(frames.getSurface());
            ask.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
            c.createCaptureSession(Arrays.asList(shown, frames.getSurface()), new CameraCaptureSession.StateCallback() {
                @Override
                public void onConfigured(CameraCaptureSession s) {
                    try {
                        s.setRepeatingRequest(ask.build(), null, worker);
                    } catch (Exception e) {
                        android.util.Log.w("RustifYT", "camera", e);
                    }
                }

                @Override
                public void onConfigureFailed(CameraCaptureSession s) {
                    finish();
                }
            }, worker);
        } catch (Exception e) {
            android.util.Log.w("RustifYT", "camera", e);
            finish();
        }
    }

    private void look(ImageReader from) {
        try (Image image = from.acquireLatestImage()) {
            if (image == null || done) return;
            Image.Plane light = image.getPlanes()[0];
            ByteBuffer b = light.getBuffer();
            byte[] seen = new byte[b.remaining()];
            b.get(seen);
            String said = Bridge.qr(seen, image.getWidth(), image.getHeight(), light.getRowStride());
            if (said == null || !said.startsWith("rustifyt://pair?")) return;
            done = true;
            runOnUiThread(() -> {
                Bridge.event("scanned", said);
                finish();
            });
        } catch (IllegalStateException closed) {
            // The screen left while a picture was on its way.
        }
    }
}
