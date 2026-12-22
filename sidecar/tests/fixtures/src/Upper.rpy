label upper:
    e "Upper file."
    $ renpy.notify(_("Saved!"))
    python:
        note = _("Python block")
        both = [_("One"), _("Two")]
    return

init python:
    odd_spaces = _("Two  spaces, \"quotes\" and back\\slash")
    odd_quotes = _('Single "quoted" text')
    odd_ctrl = _("Tab\there\nnew line")

label custom_block:
    chapter "One":
        e "Inside a custom statement."
    e "After a custom statement."
    return
