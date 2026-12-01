all: manual.pdf

CHAPTERS := $(wildcard chapters/*.tex)
ID_CHAPTERS := $(wildcard chapters-id/*.tex)

manual.pdf: manual.tex $(CHAPTERS)
	pdflatex -interaction=nonstopmode manual.tex
	pdflatex -interaction=nonstopmode manual.tex

id: manual-id.pdf

manual-id.pdf: manual-id.tex $(ID_CHAPTERS)
	pdflatex -interaction=nonstopmode manual-id.tex
	pdflatex -interaction=nonstopmode manual-id.tex

clean:
	rm -f manual.aux manual.log manual.out manual.toc
	rm -f manual-id.aux manual-id.log manual-id.out manual-id.toc
	rm -f chapters/*.aux chapters-id/*.aux
	rm -f manual.pdf manual-id.pdf

.PHONY: all id clean
