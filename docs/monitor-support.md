# Monitor support and profiles

## Which monitors work

Any monitor works if it answers DDC/CI and lists its inputs in its MCCS
capabilities string, the `60(...)` entry of the `vcp(...)` list. No built-in
support for the model is needed. The app offers the inputs in the order the
monitor lists them.

A monitor does not work when:

- it does not answer DDC/CI, or DDC/CI is turned off in its on-screen menu;
- the connection, a dock, or an adapter does not pass DDC/CI through;
- its capabilities list no inputs and no profile supplies them.

Such monitors still appear in `list` and in the popup, with a note on what is
missing.

### Troubleshooting

- "This display doesn't respond to DDC/CI" means the system sent the display a
  DDC/CI request and nothing answered. Look for a DDC/CI setting in the
  display's menu and turn it on. Many TVs don't support DDC/CI at all.
- A display can only be controlled while Windows uses it as part of the
  desktop. A display that is plugged in but turned off in Windows, for example
  the second screen in "PC screen only" mode, shows as not in use ("not in use
  by Windows" in `list`) and can't be reached until you turn it on in Display
  settings. Its alias and stable ID stay the same either way.
- While Windows duplicates displays ("Duplicate these displays"), the
  duplicated displays are listed but their inputs can't be switched
  ("duplicated by Windows" in `list`). Windows gives a DDC/CI handle for each of
  them but doesn't say which handle belongs to which display, and the app
  doesn't guess. Other displays keep working. Switch to "Extend these
  displays" to control them.
- If Windows reports more than one DDC/CI connection for one display ("Windows
  can't tell which connection is its own" in `list`), the app can't tell which
  is that display's, so it leaves the display's input alone. Other displays
  keep working.
- `probe` prints the identity even when DDC/CI fails, so you can see which
  display is which.
- On a Mac, DDC/CI needs Apple Silicon. Adapters and docks that turn the
  signal into HDMI, and some Macs' own HDMI port, may not pass DDC/CI through.
  Connect the monitor by USB-C or Thunderbolt to DisplayPort if it doesn't
  respond.
- On a Mac, two monitors of one model that report no serial number share a
  stable ID, because macOS has no lasting way to tell them apart. The app
  refuses to switch either rather than guess.
- Another program that uses DDC/CI at the same time, such as a brightness
  utility, can disturb a request. On a Mac, the app repeats one that got no
  valid answer. If errors stay, quit the other program and try again.

The app does not detect which ports carry a signal. It offers every input
the monitor lists.

## Input names

Each input has a name, used on the command line and in the configuration
file, and a label, shown in the tray app.

- Values that MCCS defines get standard names: `0x0F` is `displayport-1`
  (DisplayPort 1), `0x11` is `hdmi-1` (HDMI 1), and so on. `0x03` and `0x04`
  are `dvi-1` and `dvi-2`; HDMI has its own values.
- Any other value gets a code name and label: `0x1B` is `input-0x1b`
  (Input 0x1B).
- A profile can name a value, such as `0x1B` as `usb-c` (USB-C).

## Profiles

Vendors use codes outside MCCS for ports such as USB-C, and the codes differ
between brands and between models of one brand. Some monitors also list the
wrong inputs. A profile corrects this for one exact model. Profiles are
optional; most monitors need none.

A profile matches a monitor on three values that `probe` prints: the
manufacturer ID, the product code, and the model name. A profile can:

- name input values, replacing their standard or code names;
- add named values that the capabilities leave out, after the listed ones;
- replace the whole input list, for a monitor that lists none or the wrong
  ones.

The app has built-in profiles, compiled from `profiles.ron` in this
repository. There is currently one, for the ASUS ROG Strix OLED XG32UCWMG,
whose capabilities list the wrong inputs. Its profile names `0x1A` as
`usb-c` and lists the inputs confirmed on that monitor.

### Your own profiles

To add a model or replace a built-in profile, create `profiles.ron` in the
configuration folder, beside `config.ron` (see
[Configuration](configuration.md#location)). It uses the same format as the
built-in file. Its entries add models, and an entry for a model that has a
built-in profile replaces that profile.

The command line reads the file on every run. The tray app reads it only
when it starts, so choose **Exit** and start the tray app again after you
create or change the file.

The file must contain `version: 1`. A file with another version or none is
refused, and so is a file with two entries for the same model. If the file has
any error, the whole file is ignored and the built-in profiles apply. The
command line prints a warning, and the tray app shows the error in Settings.

### Write a profile entry

1. Use the monitor's own buttons to switch it to the port that has no good
   name, then run `probe` from the computer:

   ```text
   monitor-automation probe <monitor>
   ```

   It prints this, with the capabilities string shortened here:

   ```text
   monitor:      XEX-EXAMPLE-27Q-0001
   manufacturer: XEX
   product:      0x0001
   model:        Example 27Q
   connection:   DisplayPort
   reported:     0x0F, 0x11
   current:      0x1B
   input-source: 0x001b
   maximum:      0x0003
   inputs:       displayport-1, hdmi-1
   capabilities: (prot(monitor)type(lcd)model(Example 27Q)...vcp(... 60(0F 11) ...)...)
   ```

   Here the monitor lists DisplayPort 1 and HDMI 1 but not its USB-C port,
   which `current` shows as `0x1B`. If the monitor stops answering after the
   switch, run `probe` from a computer on the port you switched to.

2. Write the entry from `manufacturer`, `product`, and `model`, and give the
   value a name and a label:

   ```text
   (
       version: 1,
       profiles: [
           (
               name: "Example 27Q",
               manufacturer_id: "XEX",
               product_code: 0x0001,
               model_name: "Example 27Q",
               names: [
                   (value: 0x1B, name: "usb-c", label: "USB-C"),
               ],
           ),
       ],
   )
   ```

   `name` is for people and can be anything. For a monitor whose `model` is
   `-`, leave out `model_name`; the entry then matches only monitors of that
   product code that report no model name.

3. If `reported` is `-`, `unreadable`, or wrong, add the full list in the
   order you want, for example `inputs: [0x0F, 0x11, 0x1B]`. Every named
   value must be in it.

4. Restart the tray app and check the result with `list`.

### Rules for names

- A name uses lowercase letters, digits, and `-`, and a label must not be
  empty.
- Two values in one profile cannot share a name.
- A name may be a standard name, such as `hdmi-1`, for a model whose HDMI
  port uses a vendor code. The standard value then goes by its code name,
  such as `input-0x11`.
- Names that start with `input-0x` are code names. An entry may use only its
  own value's code name, such as `input-0x1b` for `0x1B`.

### Adding a built-in profile

A built-in profile has the same format and goes in `profiles.ron` at the
root of the repository. Add one only for a model you have tested, with the
input values confirmed on that monitor, and give the reason for any
`inputs` list in a comment.
