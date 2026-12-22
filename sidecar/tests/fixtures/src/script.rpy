define e = Character("Eileen")
define s = Character(_("Sayori"), color="#fff")
define narr = Character(None, kind=nvl)
default player = "Игрок"
image bg room = Solid("#000")
image eileen = Placeholder("girl")
image eileen happy = Placeholder("girl")

init python:
    tip = _("Tip of the day")
    multi = _p("""
        First line
        second line

        New paragraph
        """)

screen stats(title):
    vbox:
        text _("Strength")
        textbutton _("Close \"now\"") action Return()
        if title:
            text __("Titled")

label start:
    scene bg room
    "Hello, world!"
    e "Hi there."
    e "Hi there."
    e happy "With an attribute."
    e happy @ sad "With a temporary attribute."
    e @ happy "Only temporary."
    e "Two  spaces and   three."
    e "Quote \"inside\" and backslash \\ here."
    e "Line one\nline two."
    e "100%% sure, [player]! {b}bold{/b}{w=0.5} {{braces"
    e "Fade" with dissolve
    e "Args" (what_color="#f00")
    e "Args and with" (what_color="#f00", what_size=20) with dissolve
    "Eileen as string" "String speaker."
    "Привет, мир: ёжик."
    e 'Single quotes "x"'
    voice "a.ogg"
    e "Voiced line."
    voice "b.ogg"
    voice "c.ogg"
    "Two voices."
    extend " extended."
    nvl clear
    narr "After nvl clear."
    e "Explicit id." id my_custom_id
    pause 1.0
    play music "x.ogg"
    e "After music."
    window hide
    $ x = 1
    e "After python."
    call sub from _call_sub
    e "After call with from."
    call sub
    e "After plain call."
    jump second

label sub:
    e "In sub."
    return

label second(arg=None):
    menu:
        "What now?"
        "Go left":
            e "Left."
        "Go right" if x == 1:
            "Right."
        "Say \"hi\"  twice":
            pass
    menu named_menu:
        e "Pick one."
        "Go left":
            e "Left."
        "Unique (option)":
            jump second.inner
    if x:
        e "In if."
    else:
        e "In else."
    while x < 1:
        e "In while."
    show eileen happy
    with dissolve
    e "Nested follows."

label .inner:
    e "Local label."
    e "Hi there."
    jump сцена_один

label сцена_один:
    e "Unicode label."
    return

label _hidden:
    e "Underscore label."
    return

label outer:
    e "Outer."
    label nested_in_outer:
        e "Nested."
    e "Back in outer."
    return

label hidden_one hide:
    e "Hide label."
    return

label mono:
    """
    First paragraph
    continues here.

    Second paragraph.
    """
    e """
    Speaker paragraph.

    Another one.
    """
    return
