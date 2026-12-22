# Эталонные тесты генератора `tl`

`fixtures/src` — тестовая игра. Для каждой версии Ren'Py рядом лежат:

- `game/*.rpyc` — файлы, скомпилированные этой версией SDK;
- `expected/*.rpy` — перевод, который создал сам Ren'Py (`common.rpy` не хранится: это строки движка).

Запуск: `python -m unittest discover -s sidecar/tests`.

Чтобы добавить версию или случай, измените `fixtures/src`, скопируйте её в `<проект>/game` и выполните из папки SDK:

```
<python из lib/> renpy.py <проект> compile
<python из lib/> renpy.py <проект> translate russian --empty
```
