package app.rustifyt;

import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import java.util.ArrayList;

/** Turns what is said into words with the phone's own recognizer. */
final class Voice {
    private static SpeechRecognizer ear;

    static boolean available(Context c) {
        return SpeechRecognizer.isRecognitionAvailable(c) || Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(c);
    }

    static void start(Context c, String language) {
        stop();
        if (!available(c)) {
            Bridge.event("voice", "none");
            return;
        }
        ear = SpeechRecognizer.isRecognitionAvailable(c) ? SpeechRecognizer.createSpeechRecognizer(c) : SpeechRecognizer.createOnDeviceSpeechRecognizer(c);
        ear.setRecognitionListener(new RecognitionListener() {
            private void say(String kind, Bundle b) {
                ArrayList<String> all = b.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
                String first = all == null || all.isEmpty() ? "" : all.get(0);
                Bridge.event("voice", kind + first);
            }

            @Override public void onReadyForSpeech(Bundle b) { Bridge.event("voice", "ready"); }
            @Override public void onBeginningOfSpeech() {}
            @Override public void onRmsChanged(float db) { Bridge.event("voice", "~" + Math.max(0f, Math.min(1f, (db + 2f) / 12f))); }
            @Override public void onBufferReceived(byte[] b) {}
            @Override public void onEndOfSpeech() {}
            @Override public void onPartialResults(Bundle b) { say("?", b); }
            @Override public void onResults(Bundle b) { say("=", b); stop(); }
            @Override public void onEvent(int k, Bundle b) {}

            @Override
            public void onError(int e) {
                Bridge.event("voice", e == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ? "no" : e == SpeechRecognizer.ERROR_NETWORK || e == SpeechRecognizer.ERROR_NETWORK_TIMEOUT ? "offline" : "end");
                stop();
            }
        });
        Intent i = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            .putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, c.getPackageName());
        if (!language.isEmpty()) i.putExtra(RecognizerIntent.EXTRA_LANGUAGE, language);
        ear.startListening(i);
    }

    static void stop() {
        SpeechRecognizer was = ear;
        ear = null;
        if (was != null) was.destroy();
    }

    private Voice() {}
}
