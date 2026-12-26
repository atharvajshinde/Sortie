package io.github.atharvajshinde.sortie;

import android.os.Bundle;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;
import android.view.Gravity;
import android.widget.RelativeLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.libsdl.app.SDLActivity;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FileReader;
import java.io.FileWriter;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/** Unpacks the game's data once after installing, then lets SDL start the game. */
public class SortieActivity extends SDLActivity {
    private static final String TAG = "Sortie";
    /** First line: the version of the data. Then one line for each file: size, tab, path. */
    private static final String LIST = "data.list";

    @Override
    protected String[] getLibraries() {
        return new String[] {"c++_shared", "SDL2", "main"};
    }

    @Override
    protected void onCreate(Bundle state) {
        File own = getExternalFilesDir(null);
        if (own == null) {
            own = getFilesDir();
        }
        try {
            Os.setenv("SORTIE_DATA", data().getPath(), true);
            Os.setenv("XDG_CONFIG_HOME", own.getPath(), true);
            Os.setenv("SORTIE_LOG", new File(own, "log.txt").getPath(), true);
            Os.setenv("TMPDIR", getCacheDir().getPath(), true);
        } catch (ErrnoException e) {
            Log.e(TAG, "cannot set the folders", e);
        }
        super.onCreate(state);
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        // The next start gets a fresh process: the game sets some things up only once.
        System.exit(0);
    }

    /** SDL asks for this on the game's own thread just before the game starts. */
    @Override
    protected String[] getArguments() {
        boolean allLevels = true;
        try {
            allLevels = unpack();
        } catch (IOException e) {
            Log.e(TAG, "cannot unpack the data", e);
            runOnUiThread(() -> Toast.makeText(this, R.string.no_space, Toast.LENGTH_LONG).show());
        }
        List<String> args = new ArrayList<>(List.of("--fullscreen", "--gl", "es"));
        if (!allLevels) {
            args.addAll(List.of("--tier", "potato"));
        }
        // For tests: adb shell am start -n ... --es args "--mission 07_pair"
        String more = getIntent().getStringExtra("args");
        if (more != null && !more.trim().isEmpty()) {
            args.addAll(List.of(more.trim().split(" +")));
        }
        return args.toArray(new String[0]);
    }

    private File data() {
        return new File(getFilesDir(), "data");
    }

    /** Returns whether the app has the files of every quality level, not only Low. */
    private boolean unpack() throws IOException {
        List<String> files = new ArrayList<>();
        String version;
        try (BufferedReader r = new BufferedReader(new InputStreamReader(getAssets().open(LIST)))) {
            version = r.readLine();
            for (String line = r.readLine(); line != null; line = r.readLine()) {
                files.add(line);
            }
        }
        boolean allLevels = files.stream().anyMatch(f -> f.contains("_high"));
        File done = new File(getFilesDir(), "data.version");
        if (done.exists()) {
            try (BufferedReader r = new BufferedReader(new FileReader(done))) {
                if (version.equals(r.readLine())) {
                    return allLevels;
                }
            }
        }
        TextView[] note = new TextView[1];
        runOnUiThread(() -> note[0] = showNote());
        done.delete();
        delete(data());
        long total = 0;
        for (String line : files) {
            total += Long.parseLong(line.substring(0, line.indexOf('\t')));
        }
        long copied = 0;
        int said = -1;
        byte[] buffer = new byte[1 << 17];
        for (String line : files) {
            String path = line.substring(line.indexOf('\t') + 1);
            File to = new File(getFilesDir(), path);
            to.getParentFile().mkdirs();
            try (InputStream in = getAssets().open(path); OutputStream out = new FileOutputStream(to)) {
                for (int n = in.read(buffer); n > 0; n = in.read(buffer)) {
                    out.write(buffer, 0, n);
                    copied += n;
                    int percent = (int) (100 * copied / Math.max(total, 1));
                    if (percent != said) {
                        said = percent;
                        runOnUiThread(() -> note[0].setText(getString(R.string.unpacking, percent)));
                    }
                }
            }
        }
        if (copied != total) {
            throw new IOException("unpacked " + copied + " of " + total + " bytes");
        }
        try (FileWriter w = new FileWriter(done)) {
            w.write(version);
        }
        runOnUiThread(() -> mLayout.removeView(note[0]));
        return allLevels;
    }

    private TextView showNote() {
        TextView note = new TextView(this);
        note.setTextColor(0xffdde1da);
        note.setTextSize(20);
        note.setGravity(Gravity.CENTER);
        note.setText(getString(R.string.unpacking, 0));
        mLayout.addView(note, new RelativeLayout.LayoutParams(
                RelativeLayout.LayoutParams.MATCH_PARENT, RelativeLayout.LayoutParams.MATCH_PARENT));
        return note;
    }

    private static void delete(File f) {
        File[] inside = f.listFiles();
        if (inside != null) {
            for (File g : inside) {
                delete(g);
            }
        }
        f.delete();
    }
}
