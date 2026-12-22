python early:
    def parse_chapter(lex):
        title = lex.simple_expression()
        lex.require(":")
        return title
    def execute_chapter(title):
        pass
    renpy.register_statement("chapter", parse=parse_chapter, execute=execute_chapter, block="script")
